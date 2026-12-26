//! Native ConTeXt writer for the modeled document tree.

use crate::extensions::Extensions;
use crate::highlight::{Token, TokenKind};
use crate::latex::engine::{Section, attribute, has_class, short_decimal, token_lines};
use crate::layout::blocks::wrap_columns;
use crate::registry::{
    ArtifactSink, FormatError, FormatOptions, SyntaxHighlighting, TopLevelDivision, Writer,
};
use crate::template::{self, TemplateContext};
use crate::tex_layout::{Doc, concat};
use crate::writer::WrapMode;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Document, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, MathType, QuoteType, Row, Table,
};
use folio_core::resource::ConversionContext;
use std::collections::BTreeSet;

pub struct ContextWriter;

impl Writer for ContextWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut renderer = Renderer {
            options,
            extensions: Extensions::of_writer("context", options),
            urls: 0,
            enumerations: 0,
            error: None,
            highlights: false,
            styles: BTreeSet::new(),
        };
        let mut variables = template::begin(document, options, &mut renderer)?;
        let body = renderer.sections(&document.blocks);
        if let Some(variables) = &mut variables {
            define_variables(variables, document, options, renderer.highlights);
            if !renderer.styles.is_empty() {
                let styles = renderer.styles.iter();
                let commands = styles.map(|style| format!("\\definehighlight {style}"));
                variables.define("emphasis-commands", commands.collect::<String>());
            }
        }
        if let Some(error) = renderer.error {
            return Err(error);
        }
        let ending = body.trailing_blank_line();
        let output = if let Some(variables) = variables {
            let mut body = crate::layout::Doc::from(body.chomp());
            body.push(ending);
            template::finish("context", options, Some(variables), body)?
        } else {
            let body = body.render_with_leading_space_breaks(wrap_columns(options));
            template::finish_text("context", options, None, &body, ending)?
        };
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("context", format!("failed writing output: {error}")))
    }
}

struct Renderer<'a> {
    /// Whether there is highlighted code.
    highlights: bool,
    /// Definitions of the commands for tagged text.
    styles: BTreeSet<&'static str>,
    options: &'a FormatOptions,
    extensions: Extensions,
    urls: usize,
    /// Enclosing ordered lists, which pick the default numbering.
    enumerations: usize,
    error: Option<FormatError>,
}
impl template::FragmentWriter for Renderer<'_> {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<crate::layout::Doc, FormatError> {
        Ok(Renderer::inlines(self, inlines).chomp().into())
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<crate::layout::Doc, FormatError> {
        Ok(Renderer::blocks(self, blocks).into())
    }
}

impl Renderer<'_> {
    /// Blocks at document level, where headings open sections that last until
    /// the next heading of the same or a higher level.
    fn sections(&mut self, blocks: &[Block]) -> Doc {
        let mut result = Doc::empty();
        let mut rest = blocks;
        while let Some((block, after)) = rest.split_first() {
            rest = after;
            let rendered = match block {
                Block::Header(level, attr, title) => {
                    let count = rest
                        .iter()
                        .position(|next| leading_heading(next).is_some_and(|inner| inner <= *level))
                        .unwrap_or(rest.len());
                    let (content, following) = rest.split_at(count);
                    rest = following;
                    self.section(*level, attr, title, content)
                }
                Block::Div(attr, children) => self.section_div(attr, children),
                _ => self.block(block),
            };
            result = result.above(rendered);
        }
        result
    }

    /// A wrapper around one section lends it its identifier.
    fn section_div(&mut self, attr: &Attr, children: &[Block]) -> Doc {
        if let Some(section) = Section::of_div(attr, children) {
            let mut heading = section.heading.clone();
            if !attr.identifier.is_empty() {
                heading.identifier.clone_from(&attr.identifier);
            }
            return self.section(section.level, &heading, section.title, section.content);
        }
        let content = self.sections(children);
        wrap_div(attr, content)
    }

    fn section(&mut self, level: i64, attr: &Attr, title: &[Inline], content: &[Block]) -> Doc {
        let name = section_name(self.options.top_level_division, level, attr);
        let open = self.section_start(&format!("\\start{name}"), attr, title);
        let content = self.sections(content);
        open.then(Doc::blank())
            .then(content)
            .then(Doc::cr())
            .then(format!("\\stop{name}"))
            .then(Doc::blank())
    }

    fn section_start(&mut self, command: &str, attr: &Attr, title: &[Inline]) -> Doc {
        let mut arguments = Vec::new();
        let title = self.inlines(title);
        if !title.is_empty() {
            arguments.push(title.inside("title={", "}"));
        }
        if !attr.identifier.is_empty() {
            arguments.push(format!("reference={{{}}}", label(&attr.identifier)).into());
        }
        if has_class(attr, "unnumbered") {
            arguments.push("number=no,incrementnumber=no".into());
        }
        let command = Doc::from(command);
        if arguments.is_empty() {
            command
        } else {
            command.then(joined(arguments).inside("[", "]"))
        }
    }

    fn blocks(&mut self, blocks: &[Block]) -> Doc {
        blocks.iter().fold(Doc::empty(), |result, block| {
            let rendered = self.block(block);
            result.above(rendered)
        })
    }

    fn block(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) => {
                let content = self.inlines(inlines);
                if self.extensions.has("tagging") {
                    content.inside("\\bpar{}", "\\epar{}")
                } else {
                    content
                }
            }
            Block::Para(inlines) => {
                let mut content = self.inlines(inlines);
                if self.extensions.has("tagging") {
                    content = Doc::from("\\bpar").above(content).above("\\epar");
                }
                content.then(Doc::blank())
            }
            Block::LineBlock(lines) => {
                let mut result = Doc::from("\\startlines");
                for line in lines {
                    let line = self.inlines(line);
                    result = result.above(if line.is_empty() { Doc::blank() } else { line });
                }
                result.above("\\stoplines").then(Doc::blank())
            }
            // Headings inside other blocks cannot open a section.
            Block::Header(level, attr, title) => match self.options.top_level_division {
                None | Some(TopLevelDivision::Default) if !is_unlisted(attr) => {
                    Doc::from("\\").then(Doc::blank())
                }
                division => {
                    let name = section_name(division, *level, attr);
                    self.section_start(&format!("\\{name}"), attr, title)
                        .then(Doc::blank())
                }
            },
            Block::CodeBlock(attr, text) => self.code_block(attr, text),
            Block::RawBlock(format, text) if matches!(format.as_str(), "context" | "tex") => {
                Doc::text(text).then(Doc::blank())
            }
            Block::RawBlock(..) => Doc::empty(),
            Block::BlockQuote(children) => Doc::from("\\startblockquote")
                .above(self.blocks(children).chomp())
                .above("\\stopblockquote")
                .then(Doc::blank()),
            Block::Div(attr, children) => {
                let content = self.blocks(children);
                wrap_div(attr, content)
            }
            Block::BulletList(items) => {
                let packed = if items.iter().all(|item| is_tight(item)) {
                    "[packed]"
                } else {
                    ""
                };
                self.list(&format!("\\startitemize{packed}"), "itemize", items)
            }
            Block::OrderedList(attributes, items) => {
                let tight = items.iter().all(|item| is_tight(item));
                let options = numbering(*attributes, tight, self.enumerations);
                self.enumerations += 1;
                // Pandoc forgets what it saw inside an enumeration.
                let (urls, highlights) = (self.urls, self.highlights);
                let list = self.list(&format!("\\startenumerate{options}"), "enumerate", items);
                self.enumerations -= 1;
                (self.urls, self.highlights) = (urls, highlights);
                list
            }
            Block::DefinitionList(items) => {
                let mut result = Doc::empty();
                for (term, definitions) in items {
                    let term = self.inlines(term);
                    let content = definitions.iter().fold(Doc::empty(), |content, blocks| {
                        let rendered = self.blocks(blocks).chomp();
                        content.above_blank(rendered)
                    });
                    result = result.above_blank(
                        term.inside("\\startdescription{", "}")
                            .above(content.nest(2))
                            .above("\\stopdescription"),
                    );
                }
                result.then(Doc::blank())
            }
            Block::HorizontalRule => Doc::from("\\thinrule").then(Doc::blank()),
            Block::Figure(attr, caption, content) => self.figure(attr, caption, content),
            Block::Table(table) => self.table(table),
        }
    }

    fn list(&mut self, open: &str, name: &str, items: &[Vec<Block>]) -> Doc {
        let mut result = Doc::from(open);
        for item in items {
            let content = self.blocks(item).chomp();
            result = result.above("\\item").above(content.nest(2));
        }
        result.above(format!("\\stop{name}")).then(Doc::blank())
    }

    fn code_block(&mut self, attr: &Attr, text: &str) -> Doc {
        let is_numbered = has_class(attr, "numberLines") || has_class(attr, "number-lines");
        let tokens = self.tokens(attr, text);
        if matches!(
            self.options.syntax_highlighting,
            SyntaxHighlighting::None | SyntaxHighlighting::Idiomatic
        ) || tokens.is_none() && !is_numbered
        {
            return Doc::from("\\starttyping")
                .then(Doc::cr())
                .then(Doc::text(text))
                .then(Doc::cr())
                .then("\\stoptyping")
                .flush()
                .then(Doc::blank());
        }
        let options = if is_numbered { "[numbering=line]" } else { "" };
        self.highlights = true;
        let mut body = format!("\\starthighlighting{options}\n");
        for line in token_lines(tokens, text) {
            body.push_str(&highlighted_line(&line));
            body.push('\n');
        }
        body.push_str("\\stophighlighting");
        Doc::text(&body).flush().then(Doc::blank())
    }

    fn highlights_code(&self) -> bool {
        !matches!(
            self.options.syntax_highlighting,
            SyntaxHighlighting::None | SyntaxHighlighting::Idiomatic
        )
    }

    fn is_highlighted(&mut self, attr: &Attr, text: &str) -> bool {
        self.highlights_code() && self.tokens(attr, text).is_some()
    }

    fn tokens(&mut self, attr: &Attr, text: &str) -> Option<Vec<Token>> {
        match crate::highlight::tokenize_classes(
            &self.options.syntax_definition,
            &attr.classes,
            text,
        ) {
            Ok(tokens) => {
                self.highlights |= tokens.is_some() && self.highlights_code();
                tokens
            }
            Err(message) => {
                self.error
                    .get_or_insert_with(|| FormatError::new("context", message));
                None
            }
        }
    }

    fn figure(&mut self, attr: &Attr, caption: &Caption, content: &[Block]) -> Doc {
        let has_parts = content
            .iter()
            .any(|block| matches!(block, Block::Figure(..)));
        let mut body = self.blocks(content);
        if has_parts {
            body = Doc::from("\\startfloatcombination")
                .above(body)
                .above("\\stopfloatcombination");
        }
        let mut arguments = Vec::new();
        if !attr.identifier.is_empty() {
            arguments.push(format!("reference={}", label(&attr.identifier)).into());
        }
        let title_inlines = crate::xml_doc::blocks_to_inlines(&caption.long);
        if !title_inlines.is_empty() {
            let title = self.inlines(&title_inlines);
            arguments.push(title.inside("title={", "}"));
        }
        if let Some(short) = &caption.short {
            arguments.push(self.inlines(short).inside("list={", "}"));
        }
        joined(arguments)
            .inside("\\startplacefigure[", "]")
            .above(body)
            .above("\\stopplacefigure")
            .then(Doc::blank())
    }

    fn table(&mut self, table: &Table) -> Doc {
        let mut arguments = Vec::new();
        if table.caption.long.is_empty() {
            arguments.push("location=none".into());
        } else {
            let title = self.blocks(&table.caption.long);
            arguments.push(title.inside("title={", "}"));
        }
        if !table.attr.identifier.is_empty() {
            arguments.push(format!("reference={{{}}}", label(&table.attr.identifier)).into());
        }
        if self.extensions.has("ntb") {
            return joined(arguments)
                .inside("\\startplacetable[", "]")
                .above(self.natural_table(table))
                .above("\\stopplacetable")
                .then(Doc::blank());
        }
        let head = self.row_group(&table.head.rows, table);
        let mut body = Doc::empty();
        for section in &table.bodies {
            let intermediate = self.row_group(&section.intermediate_head, table);
            let rows = self.row_group(&section.body_rows, table);
            body = body.above(intermediate.then(rows));
        }
        let foot = self.row_group(&table.foot.rows, table);
        let section = |name: &str, content: Doc| {
            Doc::from(format!("\\startxtable{name}[{name}]"))
                .above(content)
                .above(format!("\\stopxtable{name}"))
        };
        joined(arguments)
            .inside("\\startplacetable[", "]")
            .above("\\startxtable")
            .above(section("head", head))
            .above(section("body", body))
            .above(section("foot", foot))
            .above("\\stopxtable")
            .above("\\stopplacetable")
            .then(Doc::blank())
    }

    /// A table in the markup of ConTeXt's natural tables.
    fn natural_table(&mut self, table: &Table) -> Doc {
        let mut result = Doc::empty();
        for (index, column) in table.columns.iter().enumerate() {
            let mut options = format!("align={}", natural_alignment(column.alignment));
            if let Some(width) = column.width {
                options.push_str(&format!(",width={{{}\\textwidth}}", table_width(width)));
            }
            let number = index + 1;
            result = result.above(format!("\\setupTABLE[column][{number}][{options}]"));
        }
        let section = |name: &str, rows: Doc| {
            Doc::from(format!("\\bTABLE{name}"))
                .above(rows)
                .above(format!("\\eTABLE{name}"))
        };
        let head = self.natural_rows(&table.head.rows, "TH");
        let mut body = Doc::empty();
        for part in &table.bodies {
            body = body
                .above(self.natural_rows(&part.intermediate_head, "TH"))
                .above(self.natural_rows(&part.body_rows, "TD"));
        }
        let foot = self.natural_rows(&table.foot.rows, "TD");
        result
            .above("\\bTABLE")
            .above(section("head", head))
            .above(section("body", body))
            .above(section("foot", foot))
            .above("\\eTABLE")
    }

    fn natural_rows(&mut self, rows: &[Row], command: &str) -> Doc {
        let mut result = Doc::empty();
        for row in rows {
            result = result.above("\\bTR");
            for cell in &row.cells {
                let mut options = Vec::new();
                if cell.alignment != Alignment::Default {
                    options.push(format!("align={}", natural_alignment(cell.alignment)));
                }
                if cell.column_span > 1 {
                    options.push(format!("nc={}", cell.column_span));
                }
                if cell.row_span > 1 {
                    options.push(format!("nr={}", cell.row_span));
                }
                let options = if options.is_empty() {
                    String::new()
                } else {
                    format!("[{}]", options.join(","))
                };
                let content = self.blocks(&cell.blocks);
                result = result.above(
                    content.inside(format!("\\b{command}{options} "), format!("\\e{command}")),
                );
            }
            result = result.above("\\eTR");
        }
        result
    }

    /// The last row is grouped to keep it with the rule below.
    fn row_group(&mut self, rows: &[Row], table: &Table) -> Doc {
        let layouts = cell_column_layouts(rows, table.columns.len());
        let mut result = Doc::empty();
        for (index, (row, layout)) in rows.iter().zip(layouts).enumerate() {
            let remaining_rows = i64::try_from(rows.len() - index).unwrap_or(i64::MAX);
            let mut content = Doc::from("\\startxrow");
            let mut next_column = 0;
            for (cell, column) in row.cells.iter().zip(layout.starts) {
                for missing in next_column..column {
                    if !layout.covered_from_above[missing] {
                        content = content.above(self.empty_cell(missing, table));
                    }
                }
                let span = usize::try_from(cell.column_span)
                    .unwrap_or(1)
                    .clamp(1, table.columns.len().saturating_sub(column).max(1));
                let row_span = cell.row_span.clamp(1, remaining_rows);
                content = content.above(self.cell(cell, column, table, row_span));
                next_column = column + span;
            }
            for missing in next_column..table.columns.len() {
                if !layout.covered_from_above[missing] {
                    content = content.above(self.empty_cell(missing, table));
                }
            }
            content = content.above("\\stopxrow");
            if index + 1 == rows.len() {
                content = Doc::from("\\startxrowgroup[lastrow]")
                    .above(content)
                    .above("\\stopxrowgroup");
            }
            result = result.above(content);
        }
        result
    }

    fn empty_cell(&mut self, column: usize, table: &Table) -> Doc {
        self.cell(
            &Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: Vec::new(),
            },
            column,
            table,
            1,
        )
    }

    fn cell(&mut self, cell: &Cell, column: usize, table: &Table, row_span: i64) -> Doc {
        let span = usize::try_from(cell.column_span)
            .unwrap_or(1)
            .clamp(1, table.columns.len().saturating_sub(column).max(1));
        let alignment = match cell.alignment {
            Alignment::Default => table
                .columns
                .get(column)
                .map_or(Alignment::Default, |column| column.alignment),
            alignment => alignment,
        };
        let mut options = Vec::new();
        match alignment {
            Alignment::Left => options.push("align=right".to_owned()),
            Alignment::Right => options.push("align=left".into()),
            Alignment::Center => options.push("align=middle".into()),
            Alignment::Default => {}
        }
        let mut columns = table.columns.iter().skip(column).take(span);
        let width: f64 = columns.clone().filter_map(|column| column.width).sum();
        if columns.any(|column| column.width.is_some()) {
            options.push(format!("width={{{}\\textwidth}}", table_width(width)));
        }
        if span > 1 {
            options.push(format!("nc={span}"));
        }
        if row_span > 1 {
            options.push(format!("nr={row_span}"));
        }
        let mut result = Doc::from("\\startxcell");
        if !options.is_empty() {
            result.push(format!("[{}]", options.join(",")));
        }
        let content = self.blocks(&cell.blocks);
        if content.is_empty() {
            result.push(" ");
        } else {
            result.push(Doc::space());
        }
        result.then(content).then(" \\stopxcell")
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        let mut rendered = Vec::with_capacity(inlines.len());
        for (index, inline) in inlines.iter().enumerate() {
            rendered.push(self.inline(inline));
            // A strut keeps the space that starts a line after a break.
            if matches!(inline, Inline::LineBreak)
                && match inlines.get(index + 1) {
                    Some(Inline::Space) => true,
                    Some(Inline::Str(text)) => text.starts_with('\u{a0}'),
                    _ => false,
                }
            {
                rendered.push(Doc::text("\\strut "));
            }
        }
        concat(rendered)
    }

    fn switch(&mut self, command: &str, children: &[Inline]) -> Doc {
        Doc::from(format!("{{\\{command}"))
            .then(Doc::space())
            .then(self.inlines(children))
            .then("}")
    }

    fn command(&mut self, command: &str, children: &[Inline]) -> Doc {
        self.inlines(children).inside(format!("\\{command}{{"), "}")
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(text) if self.extensions.has("smart") => {
                let mut ascii = String::with_capacity(text.len());
                for ch in escape(text).chars() {
                    match ch {
                        '\u{2013}' => ascii.push_str("--"),
                        '\u{2014}' => ascii.push_str("---"),
                        '\u{2019}' => ascii.push('\''),
                        ch => ascii.push(ch),
                    }
                }
                Doc::text(&ascii)
            }
            Inline::Str(text) => Doc::text(&escape(text)),
            Inline::Space => Doc::space(),
            Inline::SoftBreak => match self.options.wrap {
                WrapMode::Preserve => Doc::cr(),
                WrapMode::Auto | WrapMode::None => Doc::space(),
            },
            Inline::LineBreak => Doc::from("\\crlf").then(Doc::cr()),
            // Tags need commands that enclose the text.
            Inline::Emph(children) if self.extensions.has("tagging") => {
                self.styles.insert("[emph][style={\\em}]");
                self.command("emph", children)
            }
            Inline::Strong(children) if self.extensions.has("tagging") => {
                self.styles.insert("[strong][style={\\bf}]");
                self.command("strong", children)
            }
            Inline::SmallCaps(children) if self.extensions.has("tagging") => {
                self.styles.insert("[smallcaps][style={\\setsmallcaps}]");
                self.command("smallcaps", children)
            }
            Inline::Emph(children) => self.switch("em", children),
            Inline::Strong(children) => self.switch("bf", children),
            Inline::SmallCaps(children) => self.switch("setsmallcaps", children),
            Inline::Underline(children) => self.command("underbar", children),
            Inline::Strikeout(children) => self.command("overstrikes", children),
            Inline::Superscript(children) => self.command("high", children),
            Inline::Subscript(children) => self.command("low", children),
            Inline::Quoted(QuoteType::SingleQuote, children) => self.command("quote", children),
            Inline::Quoted(QuoteType::DoubleQuote, children) => self.command("quotation", children),
            Inline::Cite(_, children) => self.inlines(children),
            Inline::Code(attr, text) => {
                if !matches!(
                    self.options.syntax_highlighting,
                    SyntaxHighlighting::None | SyntaxHighlighting::Idiomatic
                ) && let Some(tokens) = self.tokens(attr, text)
                {
                    return Doc::text(&format!(
                        "\\highlight{{{}}}",
                        highlighted_inline(tokens, text)
                    ));
                }
                Doc::text(&typed(text))
            }
            Inline::Math(MathType::InlineMath, source) => Doc::text(&format!("${source}$")),
            Inline::Math(MathType::DisplayMath, source) => {
                Doc::text(&format!("\\startformula {source} \\stopformula")).then(Doc::space())
            }
            Inline::RawInline(format, text) if matches!(format.as_str(), "context" | "tex") => {
                Doc::text(text)
            }
            Inline::RawInline(..) => Doc::empty(),
            Inline::Link(_, children, target) => self.link(children, &target.url),
            Inline::Image(attr, _, target) => Doc::text(&image(attr, &target.url)),
            Inline::Note(content) => {
                let mut body = self.blocks(content).chomp().nest(2);
                // Verbatim text cannot be the argument of a command.
                if content.iter().any(contains_code) {
                    if let Some(Block::CodeBlock(attr, code)) = content.last()
                        && self.is_highlighted(attr, code)
                    {
                        body.push(Doc::cr());
                    }
                    body.inside("\\startbuffer ", "\\stopbuffer\\footnote{\\getbuffer}")
                } else {
                    body.inside("\\footnote{", "}")
                }
            }
            Inline::Span(attr, children) => {
                let mut content = self.inlines(children);
                if let Some(direction) = direction(attr) {
                    content = content.inside(format!("{{\\{direction} "), "}");
                }
                if let Some(language) = attribute(attr, "lang").and_then(language) {
                    content = content.inside(format!("{{\\language[{language}]"), "}");
                }
                if !attr.identifier.is_empty() {
                    content = Doc::from(format!("\\reference[{}]{{}}", label(&attr.identifier)))
                        .then(content);
                }
                content
            }
        }
    }

    fn link(&mut self, children: &[Inline], target: &str) -> Doc {
        let address = target.replace('#', "\\#").replace('%', "\\%");
        if let [Inline::Str(text)] = children
            && *text == crate::latex::escape::percent_decode(target)
        {
            self.urls += 1;
            let number = self.urls;
            return Doc::text(&format!(
                "\\useURL[url{number}][{address}]\\from[url{number}]"
            ));
        }
        if let Some(identifier) = target.strip_prefix('#') {
            let content = self.inlines(children);
            return content.inside("\\goto{", format!("}}[{}]", label(identifier)));
        }
        self.inlines(children)
            .inside("\\goto{", format!("}}[url({address})]"))
    }
}

fn joined(arguments: Vec<Doc>) -> Doc {
    crate::tex_layout::join(arguments, &",".into())
}

fn is_unlisted(attr: &Attr) -> bool {
    has_class(attr, "unlisted")
}

fn section_name(division: Option<TopLevelDivision>, level: i64, attr: &Attr) -> String {
    let division = division.unwrap_or(TopLevelDivision::Default);
    let depth = division.depth(level);
    let unlisted = is_unlisted(attr);
    match depth {
        ..=-1 => "part".into(),
        0 if unlisted => "title".into(),
        0 => "chapter".into(),
        _ => {
            let prefix = "sub".repeat(usize::try_from(depth - 1).unwrap_or(0).min(64));
            match division {
                _ if unlisted => format!("{prefix}subject"),
                TopLevelDivision::Default => "sectionlevel".into(),
                _ => format!("{prefix}section"),
            }
        }
    }
}

fn direction(attr: &Attr) -> Option<&'static str> {
    match attribute(attr, "dir")? {
        "rtl" => Some("righttoleft"),
        "ltr" => Some("lefttoright"),
        _ => None,
    }
}

fn define_variables(
    variables: &mut TemplateContext,
    document: &Document,
    options: &FormatOptions,
    highlights: bool,
) {
    variables.define("number-sections", options.number_sections);
    variables.define("lof", options.list_of_figures);
    variables.define("lot", options.list_of_tables);
    variables.define(
        "tagging",
        Extensions::of_writer("context", options).has("tagging"),
    );
    let references = references(&document.blocks);
    variables.define("csl-refs", references.is_some());
    variables.define(
        "csl-hanging-indent",
        references.is_some_and(|attr| has_class(attr, "hanging-indent")),
    );
    if highlights {
        let style = options.syntax_highlighting.style_name();
        let commands = crate::highlight::preamble::context(style);
        variables.define("highlighting-commands", commands);
    }
    let text = |name: &str| variables.text(name).map(|value| value.render(None));
    let language = text("lang").and_then(|tag| language(&tag));
    let direction = text("dir").and_then(|direction| match direction.as_str() {
        "rtl" => Some("r2l"),
        "ltr" => Some("l2r"),
        _ => None,
    });
    let margins = [
        ("leftmargin", "margin-left"),
        ("rightmargin", "margin-right"),
        ("top", "margin-top"),
        ("bottom", "margin-bottom"),
    ]
    .into_iter()
    .filter_map(|(key, name)| Some(format!("{key}={}", text(name)?)))
    .collect::<Vec<_>>();
    let paper = text("papersize").filter(|size| {
        size.strip_prefix(['A', 'B', 'a', 'b'])
            .is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            })
    });
    if let Some(size) = paper {
        variables.insert("papersize", size.to_uppercase());
    }
    if let Some(language) = language {
        variables.define("context-lang", language);
    }
    if let Some(direction) = direction {
        variables.define("context-dir", direction);
    }
    if !margins.is_empty() {
        variables.define("layout", margins.join(","));
    }
}

/// The attributes of the bibliography.
fn references(blocks: &[Block]) -> Option<&Attr> {
    let mut found = None;
    crate::xml_doc::walk_blocks(
        blocks,
        &mut |block| {
            if let Block::Div(attr, _) = block
                && attr.identifier == "refs"
            {
                found.get_or_insert(attr);
            }
        },
        &mut |_| {},
    );
    found
}

/// ConTeXt's name for a language tag.
fn language(tag: &str) -> Option<String> {
    let mut parts = tag.split(['-', '_']);
    let primary = parts.next()?;
    if !(2..=8).contains(&primary.len()) || !primary.bytes().all(|byte| byte.is_ascii_alphabetic())
    {
        return None;
    }
    let primary = primary.to_ascii_lowercase();
    let rest: Vec<&str> = parts
        .take_while(|part| {
            !part.is_empty()
                && part.len() <= 8
                && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
        .collect();
    let has = |part: &str| rest.iter().any(|found| found.eq_ignore_ascii_case(part));
    let with_region = |region: &str| format!("{primary}-{}", region.to_ascii_lowercase());
    Some(match primary.as_str() {
        "de" if has("1901") => "deo".into(),
        "de" => ["AT", "DE", "CH"]
            .into_iter()
            .find(|region| has(region))
            .map_or_else(|| "de".into(), with_region),
        "en" => ["US", "GB"]
            .into_iter()
            .find(|region| has(region))
            .map_or_else(|| "en".into(), with_region),
        "ar" => ["DZ", "MA", "SY", "IQ", "JO", "LB"]
            .into_iter()
            .find(|region| has(region))
            .map_or_else(|| "ar".into(), with_region),
        "el" => "gr".into(),
        "eu" => "ba".into(),
        "grc" => "agr".into(),
        "he" => "il".into(),
        "uk" => "ua".into(),
        "vi" => "vn".into(),
        "zh" => "cn".into(),
        _ => primary,
    })
}

/// The level of the heading that a block starts with.
fn leading_heading(mut block: &Block) -> Option<i64> {
    loop {
        match block {
            Block::Header(level, _, _) => return Some(*level),
            Block::Div(_, children) => block = children.first()?,
            _ => return None,
        }
    }
}

fn wrap_div(attr: &Attr, content: Doc) -> Doc {
    if attr.identifier == "refs" {
        return Doc::from("\\startcslreferences")
            .above(content)
            .above("\\stopcslreferences")
            .then(Doc::cr());
    }
    let mut content = content;
    if !attr.identifier.is_empty() {
        content = Doc::from(format!(
            "\\reference[{}]{{}}%",
            identifier_label(&attr.identifier)
        ))
        .above(content);
    }
    if let Some(direction) = direction(attr) {
        content = Doc::from(format!("\\startalignment[{direction}]"))
            .above(content)
            .above("\\stopalignment");
    }
    if let Some(language) = attribute(attr, "lang").and_then(language) {
        content = Doc::from(format!("\\start\\language[{language}]"))
            .above(content)
            .above("\\stop");
    }
    Doc::blank().then(content).then(Doc::blank())
}

fn numbering(attributes: ListAttributes, tight: bool, depth: usize) -> String {
    let style = match attributes.style {
        ListNumberStyle::LowerRoman => "r",
        ListNumberStyle::UpperRoman => "R",
        ListNumberStyle::LowerAlpha => "a",
        ListNumberStyle::UpperAlpha => "A",
        ListNumberStyle::DefaultStyle => ["n", "a", "r", "g"][depth % 4],
        ListNumberStyle::Example | ListNumberStyle::Decimal => "n",
    };
    let mut options = Vec::new();
    if attributes.start != 1 {
        options.push(format!("start={}", attributes.start));
    }
    match attributes.delimiter {
        ListNumberDelimiter::DefaultDelim => {}
        ListNumberDelimiter::Period => options.push("stopper=.".into()),
        ListNumberDelimiter::OneParen => options.push("stopper=)".into()),
        ListNumberDelimiter::TwoParens => options.push("left=(,stopper=)".into()),
    }
    let packed = if tight { ",packed" } else { "" };
    let options = if options.is_empty() {
        String::new()
    } else {
        format!("[{}]", options.join(","))
    };
    format!("[{style}{packed}]{options}")
}

fn is_tight(item: &[Block]) -> bool {
    match item.split_first() {
        None | Some((Block::Plain(_), _)) => true,
        Some((Block::BulletList(items) | Block::OrderedList(_, items), rest)) => {
            rest.is_empty() && items.iter().all(|item| is_tight(item))
        }
        Some(_) => false,
    }
}

fn contains_code(block: &Block) -> bool {
    match block {
        Block::CodeBlock(..) => true,
        Block::Plain(inlines) | Block::Para(inlines) => inlines.iter().any(
            |inline| matches!(inline, Inline::Note(content) if content.iter().any(contains_code)),
        ),
        Block::BlockQuote(children) | Block::Div(_, children) | Block::Figure(_, _, children) => {
            children.iter().any(contains_code)
        }
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter().flatten().any(contains_code)
        }
        Block::DefinitionList(items) => items
            .iter()
            .flat_map(|(_, definitions)| definitions.iter().flatten())
            .any(contains_code),
        Block::Table(table) => table
            .head
            .rows
            .iter()
            .chain(
                table
                    .bodies
                    .iter()
                    .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
            )
            .chain(&table.foot.rows)
            .flat_map(|row| &row.cells)
            .flat_map(|cell| &cell.blocks)
            .any(contains_code),
        _ => false,
    }
}

/// Column at which each cell starts, given the spans above and before it in a
/// table of `count` columns. Spans end with the table, however large they are.
pub(crate) fn cell_columns(rows: &[Row], count: usize) -> Vec<Vec<usize>> {
    cell_column_layouts(rows, count)
        .into_iter()
        .map(|layout| layout.starts)
        .collect()
}

struct CellColumnLayout {
    starts: Vec<usize>,
    covered_from_above: Vec<bool>,
}

fn cell_column_layouts(rows: &[Row], count: usize) -> Vec<CellColumnLayout> {
    let mut covered: std::collections::BTreeMap<usize, i64> = std::collections::BTreeMap::new();
    let mut result = Vec::new();
    for row in rows {
        let covered_from_above = (0..count)
            .map(|column| covered.contains_key(&column))
            .collect();
        let mut starts = Vec::new();
        let mut column = 0;
        for cell in &row.cells {
            while covered.contains_key(&column) {
                column += 1;
            }
            starts.push(column);
            let span = usize::try_from(cell.column_span)
                .unwrap_or(1)
                .clamp(1, count.saturating_sub(column).max(1));
            if cell.row_span > 1 && column < count {
                for column in column..column + span {
                    covered.insert(column, cell.row_span);
                }
            }
            column += span;
        }
        covered.retain(|_, rows| {
            *rows -= 1;
            *rows > 0
        });
        result.push(CellColumnLayout {
            starts,
            covered_from_above,
        });
    }
    result
}

fn highlighted_inline(tokens: Vec<Token>, text: &str) -> String {
    token_lines(Some(tokens), text)
        .iter()
        .map(|line| highlighted_line(line))
        .collect::<Vec<_>>()
        .join("\n")
}

fn highlighted_line(tokens: &[Token]) -> String {
    let mut out = String::new();
    let mut rest = tokens;
    if let Some((first, others)) = tokens.split_first()
        && first.kind == TokenKind::Normal
        && first.text.chars().all(|ch| ch == ' ')
    {
        out.push_str(&first.text);
        rest = others;
    }
    if rest.is_empty() {
        return out;
    }
    out.push_str("/BTEX");
    for token in rest {
        if token.kind == TokenKind::Normal && token.text.chars().all(char::is_whitespace) {
            // TeX would take several spaces for one.
            if token.text.chars().nth(1).is_some() {
                out.push_str(&format!("/ETEX{}/BTEX", token.text));
            } else {
                out.push_str(&token.text);
            }
            continue;
        }
        out.push('\\');
        out.push_str(token.kind.latex_macro());
        out.push('{');
        let mut previous = ' ';
        for (index, ch) in token.text.chars().enumerate() {
            match ch {
                '\\' => out.push_str("\\letterbackslash{}"),
                '#' => out.push_str("\\letterhash{}"),
                '%' => out.push_str("\\letterpercent{}"),
                '{' => out.push_str("\\letteropenbrace{}"),
                '}' => out.push_str("\\letterclosebrace{}"),
                '|' => out.push_str("\\letterbar{}"),
                '/' => out.push_str("\\letterslash{}"),
                '~' => out.push_str("\\lettertilde{}"),
                '_' => out.push_str("\\letterunderscore{}"),
                '$' => out.push_str("\\letterdollar{}"),
                // Keep runs of spaces from merging.
                ' ' if index > 0 && previous == ' ' => out.push_str("{ }"),
                _ => out.push(ch),
            }
            previous = ch;
        }
        out.push('}');
    }
    out.push_str("/ETEX");
    out
}

/// Inline code between delimiters that it does not contain.
fn typed(text: &str) -> String {
    if !text.contains(['{', '}']) {
        return format!("\\type{{{text}}}");
    }
    match "\"'`()[]!*+-/|;:,.=?@"
        .chars()
        .find(|ch| !text.contains(*ch))
    {
        Some(delimiter) => format!("\\type{delimiter}{text}{delimiter}"),
        None => format!("\\mono{{{}}}", escape(text)),
    }
}

fn image(attr: &Attr, target: &str) -> String {
    let source = if target.contains(':') {
        target.to_owned()
    } else {
        crate::latex::escape::percent_decode(target)
    }
    .replace('\\', "/");
    let mut out = format!("{{\\externalfigure[{source}]");
    // Only the first class names a figure setup.
    if let Some(class) = attr.classes.first() {
        out.push_str(&format!("[{}]", label(class)));
    }
    let sizes: Vec<String> = ["width", "height"]
        .into_iter()
        .filter_map(|name| {
            let value = attribute(attr, name).and_then(length)?;
            Some(format!("{name}={value}"))
        })
        .collect();
    if !sizes.is_empty() {
        out.push_str(&format!("[{}]", sizes.join(",")));
    }
    out.push('}');
    out
}

fn length(value: &str) -> Option<String> {
    let split = value
        .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(split);
    let number: f64 = number.parse().ok().filter(|number: &f64| *number < 1e6)?;
    match unit.trim() {
        "%" => Some(format!("{}\\textwidth", short_decimal(number / 100.0, 5))),
        "" | "px" => Some(format!("{}in", short_decimal(number.floor() / 96.0, 5))),
        "inch" => Some(format!("{}in", short_decimal(number, 5))),
        unit @ ("in" | "cm" | "mm" | "pt" | "pc" | "em") => {
            Some(format!("{}{unit}", short_decimal(number, 5)))
        }
        _ => None,
    }
}

/// A reference name: characters with a meaning in arguments become `ux` and
/// their code point.
fn label(identifier: &str) -> String {
    let mut out = String::with_capacity(identifier.len());
    for ch in escape(identifier).chars() {
        if "\\#[]\",{}%()|=".contains(ch) {
            out.push_str(&format!("ux{:x}", u32::from(ch)));
        } else {
            out.push(ch);
        }
    }
    out
}

fn identifier_label(identifier: &str) -> String {
    let mut out = String::with_capacity(identifier.len());
    for ch in identifier.chars() {
        if "\\#[]\",{}%()|=".contains(ch) {
            out.push_str(&format!("ux{:x}", u32::from(ch)));
        } else {
            out.push(ch);
        }
    }
    out
}

fn natural_alignment(alignment: Alignment) -> &'static str {
    match alignment {
        Alignment::Left => "right",
        Alignment::Right | Alignment::Default => "left",
        Alignment::Center => "middle",
    }
}

fn table_width(width: f64) -> String {
    let hundredths = (width * 100.0).round_ties_even() / 100.0;
    format!("{hundredths:.2}")
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        out.push_str(match ch {
            '{' => "\\{",
            '}' => "\\}",
            '\\' => "\\letterbackslash{}",
            '$' => "\\$",
            '|' => "\\letterbar{}",
            '%' => "\\letterpercent{}",
            '~' => "\\lettertilde{}",
            '#' => "\\#",
            '[' => "{[}",
            ']' => "{]}",
            '\u{a0}' => "~",
            '\u{2026}' => "\\ldots{}",
            _ => {
                out.push(ch);
                continue;
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{highlighted_inline, language, table_width};
    use crate::highlight::{Token, TokenKind};

    #[test]
    fn highlighted_inline_preserves_lines_and_trims_trailing_empty_line() {
        let tokens = |text: &str| {
            vec![Token {
                kind: TokenKind::Normal,
                text: text.into(),
            }]
        };
        assert_eq!(
            highlighted_inline(tokens("a \n b"), "a \n b"),
            "/BTEX\\NormalTok{a }/ETEX\n/BTEX\\NormalTok{ b}/ETEX"
        );
        assert_eq!(
            highlighted_inline(tokens("a \n"), "a \n"),
            "/BTEX\\NormalTok{a }/ETEX"
        );
    }

    #[test]
    fn language_rejects_invalid_primary_subtags() {
        assert_eq!(language("v35"), None);
        assert_eq!(language("a"), None);
        assert_eq!(language("abcdefghi"), None);
        assert_eq!(language("x-foo"), None);
    }

    #[test]
    fn language_normalizes_valid_tags_and_separators() {
        assert_eq!(language("en-US"), Some("en-us".into()));
        assert_eq!(language("EN_GB"), Some("en-gb".into()));
        assert_eq!(language("de-1901"), Some("deo".into()));
        assert_eq!(language("en--US"), Some("en".into()));
    }

    #[test]
    fn table_width_rounds_ties_to_even() {
        assert_eq!(table_width(0.225), "0.22");
        assert_eq!(table_width(0.235), "0.24");
        assert_eq!(table_width(0.245), "0.24");
        assert_eq!(table_width(0.255), "0.26");
    }
}
