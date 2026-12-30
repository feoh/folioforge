//! Writer for MediaWiki syntax.
//!
//! Lists use wiki markers while every item fits on marker lines. A list with
//! an item that does not is written with HTML tags, together with everything
//! nested in it.

use crate::layout::Doc;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template;
use crate::wiki::grid::{SectionGrid, column_alignment};
use crate::wiki::html::{add_style, attributes, escape};
use crate::wiki::languages::highlighted_language;
use crate::wiki::layout::Layout;
use crate::wiki::{
    curly_quotes, is_autolink, is_uri, page_target, pixels, stringify, trim_spaces,
    unformatted_label,
};
use crate::writer::WrapMode;
use folio_core::model::{
    Alignment, Attr, Block, Document, Inline, ListAttributes, ListNumberStyle, MathType, Row,
    Table, Target,
};
use folio_core::resource::ConversionContext;

pub struct MediaWikiWriter;

impl Writer for MediaWikiWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let keep_line_ends = options.wrap == WrapMode::Preserve;
        let mut renderer = Renderer {
            keep_line_ends,
            ..Renderer::default()
        };
        let variables = template::begin(document, options, &mut renderer)?;
        renderer.blocks(&document.blocks);
        if renderer.has_notes {
            renderer.out.line();
            renderer.out.text("<references />");
        }
        let output = if let Some(variables) = variables {
            let mut body = renderer.out.finish_raw_doc();
            // Other blocks end with a blank line, which merges with line ends of
            // the template and of what it includes.
            let ends_tight = matches!(
                document.blocks.last(),
                None | Some(
                    Block::Plain(_)
                        | Block::CodeBlock(..)
                        | Block::BlockQuote(_)
                        | Block::RawBlock(..)
                )
            );
            if !renderer.has_notes && !ends_tight {
                body.push(crate::layout::blankline());
            }
            template::fill("mediawiki", options, variables, body)?
        } else {
            let mut output = renderer.out.finish_raw();
            // The end of the output takes in the last line end of raw text.
            if output.ends_with("\n\n") {
                output.pop();
            }
            if !output.ends_with('\n') {
                output.push('\n');
            }
            output
        };
        sink.write_main(output.as_bytes()).map_err(|error| {
            FormatError::new("mediawiki", format!("failed writing output: {error}"))
        })
    }
}

impl template::FragmentWriter for Renderer {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let outer = std::mem::take(&mut self.out);
        Renderer::inlines(self, inlines);
        Ok(std::mem::replace(&mut self.out, outer).finish_doc())
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let outer = std::mem::take(&mut self.out);
        Renderer::blocks(self, blocks);
        Ok(std::mem::replace(&mut self.out, outer).finish_doc())
    }
}

/// The label without the spaces around it. Raw text of another format, which is
/// left out, does not keep them.
fn trim_label(mut label: &[Inline]) -> &[Inline] {
    let is_omitted =
        |inline: &Inline| matches!(inline, Inline::RawInline(format, _) if !passes_through(format));
    loop {
        label = trim_spaces(label);
        match label {
            [first, rest @ ..] if is_omitted(first) => label = rest,
            [rest @ .., last] if is_omitted(last) => label = rest,
            _ => return label,
        }
    }
}

#[derive(Default)]
struct Renderer {
    out: Layout,
    has_notes: bool,
    /// Write soft breaks as line ends.
    keep_line_ends: bool,
    /// Inside a definition term, which a colon would end.
    in_term: bool,
    /// Inside a link label, where another link is only a span.
    in_link: bool,
    /// Markers of the enclosing wiki lists; empty outside lists.
    markers: String,
    /// Inside a list written with HTML tags.
    tags: bool,
    /// The block before left a blank line.
    after_blank_line: bool,
    /// Line ends at the start of the next raw inline are dropped.
    trim_leading_raw_inline: bool,
}

const LINE_START_MARKUP: [char; 4] = ['*', '#', ':', ';'];

impl Renderer {
    fn blocks(&mut self, blocks: &[Block]) {
        let start = self.out.mark();
        for block in blocks {
            if self.out.has_text_since(start) {
                self.out.line();
            }
            self.block(block);
        }
    }

    /// Blocks that sit directly between two pieces of markup.
    fn enclosed(&mut self, open: &str, blocks: &[Block], close: &str) {
        self.out.text(open);
        let start = self.out.mark();
        self.blocks(blocks);
        self.out.chomp(start);
        self.out.text(close);
    }

    fn block(&mut self, block: &Block) {
        // The line ends that open a raw inline fall into the blank line that the
        // block before left, unless a tag or a marker comes first.
        self.trim_leading_raw_inline = self.after_blank_line
            && !self.tags
            && matches!(block, Block::Plain(_) | Block::Para(_));
        self.after_blank_line = false;
        self.block_content(block);
        self.after_blank_line = !matches!(block, Block::Plain(_));
    }

    fn block_content(&mut self, block: &Block) {
        match block {
            Block::Plain(inlines) => self.inlines(inlines),
            Block::Para(inlines) => match inlines.as_slice() {
                [Inline::Image(attr, label, target)] if target.title.starts_with("fig:") => {
                    self.image(attr, label, target, target.title.strip_prefix("fig:"));
                }
                _ => self.paragraph(|this| this.inlines(inlines), first_character(inlines)),
            },
            Block::LineBlock(lines) => self.paragraph(
                |this| {
                    for (index, line) in lines.iter().enumerate() {
                        if index > 0 {
                            this.line_break();
                        }
                        this.inlines(line);
                    }
                },
                lines.first().and_then(|line| first_character(line)),
            ),
            Block::Header(level, attr, inlines) => {
                let marks = "=".repeat(usize::try_from(*level).unwrap_or(0));
                let automatic = stringify(inlines).replace(' ', "_");
                if !attr.identifier.is_empty() && attr.identifier != automatic {
                    // Pandoc escapes nothing here, which lets a quotation mark or
                    // a bracket end the tag. A lone ampersand does no harm.
                    let id = escape(&attr.identifier).replace("&amp;", "&");
                    self.out.text(&format!("<span id=\"{id}\"></span>"));
                    self.out.line();
                }
                self.out.text(&marks);
                self.out.space();
                self.inlines(inlines);
                self.out.space();
                self.out.text(&marks);
                self.out.blank();
            }
            Block::CodeBlock(attr, code) => self.code_block(attr, code),
            Block::RawBlock(format, text) => {
                if passes_through(format) {
                    // A blank line before the block takes in its first line ends.
                    self.out.text(if self.out.ends_in_blank_line() {
                        text.trim_start_matches('\n')
                    } else {
                        text
                    });
                }
            }
            Block::BlockQuote(children) => {
                self.out.text("<blockquote>");
                let start = self.out.mark();
                self.blocks(children);
                self.out.chomp(start);
                self.out.line();
                self.out.text("</blockquote>");
            }
            Block::BulletList(items) => self.list(None, items),
            Block::OrderedList(attributes, items) => self.list(Some(attributes), items),
            Block::DefinitionList(items) => self.definition_list(items),
            Block::HorizontalRule => {
                self.out.blank();
                self.out.text("-----");
                self.out.blank();
            }
            Block::Table(table) => self.table(table),
            Block::Div(attr, children) => self.division(attr, children),
            Block::Figure(attr, _, children) => {
                let mut attr = attr.clone();
                attr.classes.insert(0, "figure".to_owned());
                // Unlike a div, a figure names each of its classes once.
                let mut seen = std::collections::HashSet::new();
                attr.classes.retain(|class| seen.insert(class.clone()));
                self.division(&attr, children);
            }
        }
    }

    fn paragraph(&mut self, contents: impl FnOnce(&mut Self), first: Option<char>) {
        if self.tags {
            self.out.text("<p>");
            contents(self);
            self.out.text("</p>");
        } else {
            if first.is_some_and(|first| LINE_START_MARKUP.contains(&first)) {
                self.out.text("<nowiki></nowiki>");
            }
            contents(self);
            if self.markers.is_empty() {
                self.out.blank();
            }
        }
    }

    fn division(&mut self, attr: &Attr, children: &[Block]) {
        // A line can be broken between the attributes.
        for (index, attribute) in attributes(attr).split("\" ").enumerate() {
            if index == 0 {
                self.out.text("<div");
            } else {
                self.out.text("\"");
                self.out.space();
            }
            self.out.text(attribute);
        }
        self.out.text(">");
        self.out.line();
        self.blocks(children);
        self.out.line();
        self.out.text("</div>");
        self.out.blank();
    }

    fn code_block(&mut self, attr: &Attr, code: &str) {
        let Some(language) = highlighted_language(attr) else {
            let class = if attr.classes.is_empty() {
                String::new()
            } else {
                format!(" class=\"{}\"", escape(&attr.classes.join(" ")))
            };
            self.out.text(&format!(
                "<pre{class}>{}</pre>",
                escape(&without_control_characters(code))
            ));
            return;
        };
        let numbered = attr
            .classes
            .iter()
            .any(|class| matches!(class.as_str(), "numberLines" | "number-lines"));
        let line = if numbered { " line" } else { "" };
        let start = attr
            .key_values
            .iter()
            .find(|(name, _)| name == "startFrom")
            .map(|(_, value)| format!(" start=\"{}\"", escape(value)))
            .unwrap_or_default();
        self.out.text(&format!(
            "<syntaxhighlight lang=\"{language}\"{line}{start}>{code}</syntaxhighlight>"
        ));
    }

    fn list(&mut self, ordered: Option<&ListAttributes>, items: &[Vec<Block>]) {
        let simple = !self.tags && is_simple_list(ordered, items);
        if simple {
            self.markers.push(if ordered.is_some() { '#' } else { '*' });
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    self.out.line();
                }
                self.out.text(&self.markers);
                self.out.space();
                let start = self.out.mark();
                self.blocks(item);
                self.out.chomp(start);
            }
            self.markers.pop();
            self.end_wiki_list();
            return;
        }
        let outer = std::mem::replace(&mut self.tags, true);
        self.markers.push('*');
        let name = if ordered.is_some() { "ol" } else { "ul" };
        let attributes = ordered.map(ordered_list_attributes).unwrap_or_default();
        self.out.text(&format!("<{name}{attributes}>"));
        self.out.line();
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                self.out.line();
            }
            self.enclosed("<li>", item, "</li>");
        }
        self.out.text(&format!("</{name}>"));
        self.out.blank();
        self.markers.pop();
        self.tags = outer;
    }

    fn end_wiki_list(&mut self) {
        if self.markers.is_empty() {
            self.out.blank();
        } else {
            self.out.line();
        }
    }

    fn term(&mut self, term: &[Inline]) {
        let outer = std::mem::replace(&mut self.in_term, true);
        self.inlines(term);
        self.in_term = outer;
    }

    fn definition_list(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) {
        if !self.tags && is_simple_definition_list(items) {
            for (index, (term, definitions)) in items.iter().enumerate() {
                if index > 0 {
                    self.out.line();
                }
                self.markers.push(';');
                self.out.text(&self.markers);
                self.out.space();
                self.term(term);
                for definition in definitions {
                    self.out.line();
                    self.markers.pop();
                    self.out.text(&format!("{}: ", self.markers));
                    self.markers.push(';');
                    let start = self.out.mark();
                    self.blocks(definition);
                    self.out.chomp(start);
                }
                self.markers.pop();
            }
            self.end_wiki_list();
            return;
        }
        let outer = std::mem::replace(&mut self.tags, true);
        self.markers.push(';');
        self.out.text("<dl>");
        self.out.line();
        for (index, (term, definitions)) in items.iter().enumerate() {
            if index > 0 {
                self.out.line();
            }
            self.out.text("<dt>");
            self.term(trim_spaces(term));
            self.out.text("</dt>");
            if definitions.is_empty() {
                self.out.line();
            }
            for definition in definitions {
                self.out.line();
                self.enclosed("<dd>", definition, "</dd>");
            }
        }
        self.out.text("</dl>");
        self.out.blank();
        self.markers.pop();
        self.tags = outer;
    }

    fn table(&mut self, table: &Table) {
        let mut attr = table.attr.clone();
        attr.classes.insert(0, "wikitable".to_owned());
        self.out.text(&format!("{{|{}", attributes(&attr)));
        self.out.line();
        if !table.caption.long.is_empty() {
            self.enclosed("|+ ", &table.caption.long, "");
            self.out.line();
        }
        self.table_rows(table, &table.head.rows, table.columns.len());
        for body in &table.bodies {
            let head_columns = usize::try_from(body.row_head_columns).unwrap_or(0);
            self.table_rows(table, &body.intermediate_head, table.columns.len());
            self.table_rows(table, &body.body_rows, head_columns);
        }
        self.table_rows(table, &table.foot.rows, table.columns.len());
        self.out.text("|}");
        self.out.blank();
    }

    /// Rows whose first `head_columns` columns are header cells.
    fn table_rows(&mut self, table: &Table, rows: &[Row], head_columns: usize) {
        let mut grid = SectionGrid::new(table.columns.len(), rows.len(), head_columns);
        for row in rows {
            self.out.text(&format!("|-{}", attributes(&row.attr)));
            self.out.line();
            for placed in grid.place(row) {
                let head = placed.column < head_columns;
                self.out.text(if head { "!" } else { "|" });
                let mut attr = placed
                    .cell
                    .map_or_else(Attr::empty, |cell| cell.attr.clone());
                let alignment = match placed.cell.map(|cell| cell.alignment) {
                    None | Some(Alignment::Default) => column_alignment(table, placed.column),
                    Some(alignment) => alignment,
                };
                let direction = match alignment {
                    Alignment::Left => Some("left"),
                    Alignment::Right => Some("right"),
                    Alignment::Center => Some("center"),
                    Alignment::Default => None,
                };
                if let Some(direction) = direction {
                    add_style(&mut attr, &format!("text-align: {direction};"));
                }
                for (name, span) in [
                    ("colspan", placed.column_span),
                    ("rowspan", placed.row_span),
                ] {
                    if span > 1 {
                        attr.key_values
                            .insert(0, (name.to_owned(), span.to_string()));
                    }
                }
                let attributes = attributes(&attr);
                if !attributes.is_empty() {
                    self.out.text(&format!("{attributes}|"));
                }
                self.out.space();
                if let Some(cell) = placed.cell {
                    let start = self.out.mark();
                    self.blocks(&cell.blocks);
                    self.out.chomp(start);
                }
                self.out.line();
            }
        }
    }

    fn line_break(&mut self) {
        self.out.text("<br />");
        self.out.line();
    }

    fn inlines(&mut self, inlines: &[Inline]) {
        for (index, inline) in inlines.iter().enumerate() {
            if index > 0
                && matches!(&inlines[index - 1], Inline::Str(text) if text.ends_with('['))
                && matches!(inline, Inline::Link(..) | Inline::Image(..))
            {
                self.out.text("<nowiki/>");
            }
            self.inline(inline);
        }
    }

    fn wrapped(&mut self, open: &str, inlines: &[Inline], close: &str) {
        self.out.text(open);
        self.inlines(inlines);
        self.out.text(close);
    }

    fn inline(&mut self, inline: &Inline) {
        if !matches!(inline, Inline::RawInline(_, _)) {
            self.trim_leading_raw_inline = false;
        }
        match inline {
            Inline::Str(text) => {
                let escaped = escape(&without_control_characters(text));
                if self.in_term {
                    self.out.text(&escaped.replace(':', "<nowiki>:</nowiki>"));
                } else if text.contains("://") {
                    self.out.text(&format!("<nowiki>{escaped}</nowiki>"));
                } else {
                    self.out.text(&escaped);
                }
            }
            Inline::SoftBreak if self.keep_line_ends && (self.tags || self.markers.is_empty()) => {
                self.out.line()
            }
            Inline::Space | Inline::SoftBreak => self.out.space(),
            Inline::LineBreak => self.line_break(),
            Inline::Emph(children) => self.wrapped("''", children, "''"),
            Inline::Strong(children) => self.wrapped("'''", children, "'''"),
            Inline::Underline(children) => self.wrapped("<u>", children, "</u>"),
            Inline::Strikeout(children) => self.wrapped("<s>", children, "</s>"),
            Inline::Superscript(children) => self.wrapped("<sup>", children, "</sup>"),
            Inline::Subscript(children) => self.wrapped("<sub>", children, "</sub>"),
            Inline::SmallCaps(children) | Inline::Cite(_, children) => self.inlines(children),
            Inline::Span(attr, children) => {
                self.wrapped(&format!("<span{}>", attributes(attr)), children, "</span>");
            }
            Inline::Quoted(kind, children) => {
                let (open, close) = curly_quotes(*kind);
                self.wrapped(&open.to_string(), children, &close.to_string());
            }
            Inline::Code(_, code) => {
                let code = escape(&without_control_characters(code));
                self.out.text(&format!("<code>{code}</code>"));
            }
            Inline::Math(kind, formula) => {
                let display = match kind {
                    MathType::InlineMath => "inline",
                    MathType::DisplayMath => "block",
                };
                self.out
                    .text(&format!("<math display=\"{display}\">{formula}</math>"));
            }
            Inline::RawInline(format, text) => {
                if passes_through(format) {
                    let text = if self.trim_leading_raw_inline {
                        text.trim_start_matches('\n')
                    } else {
                        text
                    };
                    self.trim_leading_raw_inline = false;
                    self.out.text(text);
                }
            }
            Inline::Link(attr, label, _) if self.in_link => {
                self.wrapped(&format!("<span{}>", attributes(attr)), label, "</span>");
            }
            Inline::Link(_, label, target) => {
                self.in_link = true;
                let outer = std::mem::replace(&mut self.out.keeps_lines, true);
                self.link(label, &target.url);
                self.out.keeps_lines = outer;
                self.in_link = false;
            }
            Inline::Image(attr, label, target) => {
                let outer = std::mem::replace(&mut self.out.keeps_lines, true);
                self.image(attr, label, target, None);
                self.out.keeps_lines = outer;
            }
            Inline::Note(blocks) => {
                self.has_notes = true;
                self.out.text("<ref>");
                let start = self.out.open();
                let outer = std::mem::replace(&mut self.out.keeps_lines, true);
                self.blocks(blocks);
                self.out.keeps_lines = outer;
                self.out.chomp(start);
                self.out.text("</ref>");
            }
        }
    }

    fn link(&mut self, label: &[Inline], url: &str) {
        // A space around the address already makes it a label of its own.
        let is_autolink = is_autolink(label, url) && crate::layout::blocks::is_uri(url);
        let label = trim_label(label);
        if is_uri(url) {
            if is_autolink && !url.chars().any(|character| matches!(character, '\\' | '|')) {
                self.out.text(url);
            } else {
                self.wrapped(&format!("[{url} "), label, "]");
            }
            return;
        }
        let page = page_target(url);
        if unformatted_label(label).is_some_and(|label| label == url) && !url.contains("://") {
            self.out.text(&format!("[[{page}]]"));
        } else {
            self.wrapped(&format!("[[{page}|"), label, "]]");
        }
    }

    /// `figure_title` is set for a paragraph that is a captioned image.
    fn image(
        &mut self,
        attr: &Attr,
        label: &[Inline],
        target: &Target,
        figure_title: Option<&str>,
    ) {
        let label = trim_label(label);
        let has_label = !unformatted_label(label).is_some_and(|label| label.is_empty());
        if is_uri(&target.url) {
            self.has_notes |= contains_note(label);
            self.out
                .text(&format!("<nowiki></nowiki>{}<nowiki></nowiki>", target.url));
            return;
        }
        let mut options = format!("[[File:{}", target.url);
        if figure_title.is_some() {
            options.push_str("|thumb|none");
        }
        match (pixels(attr, "width"), pixels(attr, "height")) {
            (Some(width), Some(height)) => options.push_str(&format!("|{width}x{height}px")),
            (Some(width), None) => options.push_str(&format!("|{width}px")),
            (None, Some(height)) => options.push_str(&format!("|x{height}px")),
            (None, None) => {}
        }
        if !attr.classes.is_empty() {
            options.push_str(&format!("|class={}", escape(&attr.classes.join(" "))));
        }
        self.out.text(&options);
        match figure_title {
            Some("") if has_label => {
                self.out.text("|alt=");
                self.inlines(label);
            }
            Some("") | None => {}
            Some(title) => self.out.text(&format!("|alt={title}")),
        }
        if has_label {
            self.out.text("|");
            self.inlines(label);
        } else if figure_title.is_none() && !target.title.is_empty() {
            self.out.text(&format!("|{}", target.title));
        }
        self.out.text("]]");
    }
}

fn passes_through(format: &str) -> bool {
    format.eq_ignore_ascii_case("mediawiki") || format.eq_ignore_ascii_case("html")
}

fn ordered_list_attributes(attributes: &ListAttributes) -> String {
    let mut out = String::new();
    if attributes.start != 1 {
        out.push_str(&format!(" start=\"{}\"", attributes.start));
    }
    let style = match attributes.style {
        ListNumberStyle::DefaultStyle => return out,
        ListNumberStyle::Example => "example",
        ListNumberStyle::Decimal => "decimal",
        ListNumberStyle::LowerRoman => "lower-roman",
        ListNumberStyle::UpperRoman => "upper-roman",
        ListNumberStyle::LowerAlpha => "lower-alpha",
        ListNumberStyle::UpperAlpha => "upper-alpha",
    };
    out.push_str(&format!(" style=\"list-style-type: {style};\""));
    out
}

fn is_simple_list(ordered: Option<&ListAttributes>, items: &[Vec<Block>]) -> bool {
    ordered.is_none_or(|attributes| {
        attributes.start == 1
            && matches!(
                attributes.style,
                ListNumberStyle::DefaultStyle | ListNumberStyle::Decimal
            )
    }) && items.iter().all(|item| is_simple_item(item))
}

fn is_simple_definition_list(items: &[(Vec<Inline>, Vec<Vec<Block>>)]) -> bool {
    items
        .iter()
        .flat_map(|(_, definitions)| definitions)
        .all(|definition| is_simple_item(definition))
}

/// Whether an item is at most a paragraph followed by one simple list.
fn is_simple_item(item: &[Block]) -> bool {
    let is_text = |block: &Block| matches!(block, Block::Plain(_) | Block::Para(_));
    match item {
        [] => true,
        [block] => is_text(block) || is_simple_sublist(block),
        [first, second] => is_text(first) && is_simple_sublist(second),
        _ => false,
    }
}

fn is_simple_sublist(block: &Block) -> bool {
    match block {
        Block::BulletList(items) => is_simple_list(None, items),
        Block::OrderedList(attributes, items) => is_simple_list(Some(attributes), items),
        Block::DefinitionList(items) => is_simple_definition_list(items),
        _ => false,
    }
}

/// First character written for `inlines`, looking through leading spaces and
/// wrappers that write nothing themselves.
fn first_character(inlines: &[Inline]) -> Option<char> {
    inlines.iter().find_map(|inline| match inline {
        Inline::Str(text) if text.contains("://") => Some('<'),
        Inline::Str(text) => text.chars().next(),
        Inline::RawInline(format, text) if passes_through(format) => text.chars().next(),
        Inline::RawInline(_, _) | Inline::Space | Inline::SoftBreak => None,
        Inline::SmallCaps(children) | Inline::Cite(_, children) => first_character(children),
        _ => Some('<'),
    })
}

fn contains_note(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Note(_) => true,
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Quoted(_, children)
        | Inline::Cite(_, children)
        | Inline::Span(_, children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _) => contains_note(children),
        _ => false,
    })
}

/// Text without the characters that XML forbids.
fn without_control_characters(text: &str) -> String {
    text.chars()
        .filter(|character| {
            !matches!(*character, '\u{0}'..='\u{8}' | '\u{b}'..='\u{c}' | '\u{e}'..='\u{1f}')
        })
        .collect()
}
