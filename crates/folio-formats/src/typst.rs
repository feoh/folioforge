//! Native Typst readers and writers for the modeled document tree.
pub(crate) mod reader;

use crate::extensions::Extensions;
use crate::highlight::{CustomSyntaxDefinition, Token};
use crate::latex::engine::{attribute, has_class, token_lines};
use crate::math::UnconvertedMath;
use crate::registry::{
    ArtifactSink, CaptionPosition, FormatError, FormatOptions, SyntaxHighlighting, Writer,
};
use crate::template::{self, TemplateContext};
use crate::tex_layout::{Doc, concat, join, stack};
use crate::texmath::typst::string;
use crate::writer::WrapMode;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, Document, Inline,
    ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType, MetaValue, QuoteType, Row,
    Table,
};
use folio_core::resource::ConversionContext;
pub use reader::TypstReader;
use std::cell::RefCell;

pub struct TypstWriter;

impl Writer for TypstWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        crate::highlight::validate_style(&options.syntax_highlighting, "typst")?;
        let extensions = Extensions::of_writer("typst", options);
        let mut writer = Renderer {
            wrap: options.wrap,
            citations: extensions.has("citations"),
            smart: extensions.has("smart"),
            highlighting: options.syntax_highlighting.clone(),
            syntax_definition: options.syntax_definition.clone(),
            error: RefCell::new(None),
            in_term: std::cell::Cell::new(false),
            unconverted_math: UnconvertedMath::default(),
        };
        let mut variables = template::begin(document, options, &mut writer)?;
        if let Some(variables) = &mut variables {
            define_variables(variables, document, options);
        }
        let body = writer.blocks(&document.blocks);
        if let Some(error) = writer.error.take() {
            return Err(FormatError::new("typst", error));
        }
        writer.unconverted_math.warn(context);
        let ending = body.trailing_blank_line();
        let mut body = crate::layout::Doc::from(body.chomp());
        body.push(ending);
        let output = template::finish("typst", options, variables, body)?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("typst", format!("failed writing output: {error}")))
    }
}

fn define_variables(variables: &mut TemplateContext, document: &Document, options: &FormatOptions) {
    let extensions = Extensions::of_writer("typst", options);
    variables.define("toc-depth", options.toc_depth.to_string());
    variables.define("smart", extensions.has("smart"));
    variables.define("citations", extensions.has("citations"));
    if options.number_sections {
        variables.define("section-numbering", "1.1.1.1.1");
    }
    if styles_tokens(&options.syntax_highlighting) && has_code(&document.blocks) {
        let palette = crate::highlight::looks::Palette::of(&options.syntax_highlighting);
        let definitions = crate::highlight::preamble::typst(&palette);
        variables.define("highlighting-definitions", definitions);
    }
    crate::xml_doc::walk_blocks(
        &document.blocks,
        &mut |block| {
            if let Block::Div(attr, _) = block
                && has_class(attr, "csl-bib-body")
            {
                variables.define("csl-settings", true);
                if has_class(attr, "hanging-indent") {
                    variables.define("csl-hanging-indent", "1.5em");
                }
                if let Some(spacing) = attribute(attr, "entry-spacing") {
                    variables.define("csl-entry-spacing", format!("{spacing}em"));
                }
            }
        },
        &mut |_| {},
    );
    variables.define("page-numbering", "1");
    let side = |position, default| match position {
        Some(CaptionPosition::Above) => "top",
        Some(CaptionPosition::Below) => "bottom",
        None => default,
    };
    let markup = &options.markup;
    variables.define(
        "table-caption-position",
        side(markup.table_caption_position, "top"),
    );
    variables.define(
        "figure-caption-position",
        side(markup.figure_caption_position, "bottom"),
    );
    let language = variables.text("lang").map(|language| language.render(None));
    if let Some(language) = language.filter(|tag| primary_language(tag).is_some()) {
        // The value is escaped text, in which `_` has a backslash.
        let language = language.replace('\\', "");
        let mut parts = language.split(['-', '_']);
        variables.insert("lang", parts.next().unwrap_or_default().to_lowercase());
        // A region has two letters or three digits; scripts have four letters.
        if let Some(region) = parts.find(|part| {
            part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_alphabetic())
                || part.len() == 3 && part.bytes().all(|byte| byte.is_ascii_digit())
        }) {
            variables.define("region", region.to_uppercase());
        }
    }
    // Pandoc translates the word for the language in the metadata.
    let language = template::line_field(document, "lang");
    let language = crate::layout::blocks::stringify(&language);
    let abstract_title = crate::html::terms::abstract_title(&language);
    if !abstract_title.is_empty() {
        variables.define("abstract-title", abstract_title);
    }
    let mut cited = Vec::new();
    let mut cites_all = false;
    if let Some(value) = document.metadata.get("nocite") {
        let mut collect = |inline: &Inline| {
            if let Inline::Cite(citations, _) = inline {
                for citation in citations {
                    cites_all |= citation.id == "*";
                    cited.push(citation.id.clone());
                }
            }
        };
        match value {
            MetaValue::Inlines(inlines) => crate::xml_doc::walk_blocks(
                &[Block::Plain(inlines.clone())],
                &mut |_| {},
                &mut collect,
            ),
            MetaValue::Blocks(blocks) => {
                crate::xml_doc::walk_blocks(blocks, &mut |_| {}, &mut collect);
            }
            _ => {}
        }
    }
    if cites_all {
        variables.define("full-bibliography", true);
    } else {
        variables.define("nocite-ids", cited);
    }
}

fn has_code(blocks: &[Block]) -> bool {
    let found = std::cell::Cell::new(false);
    crate::xml_doc::walk_blocks(
        blocks,
        &mut |block| found.set(found.get() || matches!(block, Block::CodeBlock(..))),
        &mut |inline| found.set(found.get() || matches!(inline, Inline::Code(..))),
    );
    found.get()
}

impl template::FragmentWriter for Renderer {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<crate::layout::Doc, FormatError> {
        Ok(Renderer::inlines(self, inlines, Position::Inside).into())
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<crate::layout::Doc, FormatError> {
        Ok(Renderer::blocks(self, blocks).into())
    }
}

struct Renderer {
    wrap: WrapMode,
    /// Write citations as Typst markup instead of their text.
    citations: bool,
    /// Typst makes quotation marks and dashes from ASCII characters.
    smart: bool,
    highlighting: SyntaxHighlighting,
    syntax_definition: Vec<CustomSyntaxDefinition>,
    error: RefCell<Option<String>>,
    /// Inside the term of a definition, where a colon ends the term.
    in_term: std::cell::Cell<bool>,
    unconverted_math: UnconvertedMath,
}

/// Where a string stands, which decides whether its first character could be
/// read as markup.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Position {
    /// First thing in a content block of a text function.
    ContentStart,
    /// After a space.
    AfterSpace,
    Inside,
}

/// The calls that show the tokens of a line.
fn token_calls(tokens: &[Token]) -> String {
    tokens
        .iter()
        .map(|token| format!("#{}({});", token.kind.latex_macro(), string(&token.text)))
        .collect()
}

/// Typst highlights code by itself unless a style is asked for.
fn styles_tokens(highlighting: &SyntaxHighlighting) -> bool {
    matches!(
        highlighting,
        SyntaxHighlighting::Style(_) | SyntaxHighlighting::Theme(_)
    )
}

impl Renderer {
    fn styles_tokens(&self) -> bool {
        styles_tokens(&self.highlighting)
    }

    fn language<'a>(&self, attr: &'a Attr) -> Option<&'a String> {
        match self.highlighting {
            SyntaxHighlighting::None => None,
            _ => attr.classes.first(),
        }
    }

    fn tokens(&self, attr: &Attr, text: &str) -> Option<Vec<Token>> {
        let definitions = &self.syntax_definition;
        crate::highlight::tokenize_classes(definitions, &attr.classes, text).unwrap_or_else(
            |message| {
                self.error.borrow_mut().get_or_insert(message);
                None
            },
        )
    }

    fn highlighted(&self, attr: &Attr, text: &str) -> Doc {
        let mut settings = String::new();
        if has_class(attr, "numberLines") || has_class(attr, "number-lines") {
            let start = crate::highlight::start_line(attr);
            settings = format!("number: true, start: {start}, ");
        }
        let lines = if text.is_empty() {
            Vec::new()
        } else {
            token_lines(self.tokens(attr, text), text)
        };
        let lines = lines
            .iter()
            .map(|line| format!("[{}],", token_calls(line)))
            .collect::<Vec<_>>()
            .join("\n");
        Doc::cr()
            .then(format!("#Skylighting({settings}({lines}));"))
            .then(Doc::cr())
    }

    fn blocks(&self, blocks: &[Block]) -> Doc {
        stack(blocks.iter().map(|block| self.block(block)))
    }

    fn block(&self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) => self.paragraph(inlines),
            Block::Para(inlines) => self.paragraph(inlines).then(Doc::blank()),
            Block::LineBlock(lines) => self
                .paragraph(&lines.join(&Inline::LineBreak))
                .then(Doc::blank()),
            Block::Header(level, attr, title) => self.heading(*level, attr, title),
            Block::CodeBlock(attr, text) if self.styles_tokens() => self.highlighted(attr, text),
            Block::CodeBlock(attr, text) => {
                let fence = "`".repeat(longest_backtick_run(text).max(2) + 1);
                let language = match self.highlighting {
                    SyntaxHighlighting::None => "",
                    _ => attr.classes.first().map_or("", String::as_str),
                };
                Doc::from(format!("{fence}{language}"))
                    .above(Doc::text(text))
                    .above(fence)
                    .then(Doc::blank())
            }
            Block::RawBlock(format, text) if format == "typst" => Doc::text(text),
            Block::RawBlock(..) => Doc::empty(),
            Block::HorizontalRule => Doc::blank().then("#divider()").then(Doc::blank()),
            Block::BlockQuote(children) => Doc::from("#quote(block: true)[")
                .above(self.blocks(children).chomp())
                .above("]")
                .then(Doc::blank()),
            Block::Div(attr, children) => self.div(attr, children),
            Block::BulletList(items) => self.items(items, "- ").then(Doc::blank()),
            Block::OrderedList(attributes, items) => self.ordered_list(*attributes, items),
            Block::DefinitionList(items) => self.definition_list(items),
            Block::Figure(attr, caption, content) => self.figure(attr, caption, content),
            Block::Table(table) => self.table(table),
        }
    }

    fn paragraph(&self, inlines: &[Inline]) -> Doc {
        self.inlines_with_anchor(inlines, Position::Inside)
    }

    fn inlines_with_anchor(&self, inlines: &[Inline], position: Position) -> Doc {
        // A label must have something before it to attach to.
        let anchor = match inlines.first() {
            Some(Inline::Span(attr, _)) if !attr.identifier.is_empty() => "\u{200b}",
            _ => "",
        };
        Doc::from(anchor).then(self.inlines(inlines, position))
    }

    fn heading(&self, level: i64, attr: &Attr, title: &[Inline]) -> Doc {
        let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
        let unnumbered = has_class("unnumbered");
        let unlisted = has_class("unlisted");
        let title = self.paragraph(title);
        let heading = if unnumbered || unlisted {
            let mut options = format!("level: {level}");
            if unlisted {
                options.push_str(", outlined: false");
            }
            if unnumbered {
                options.push_str(", numbering: none");
            }
            title.inside(format!("#heading({options})["), "]")
        } else if level == 0 {
            Doc::from(" ").then(title.nowrap_preserving_spaces())
        } else {
            let marks = "=".repeat(usize::try_from(level).unwrap_or(1).clamp(1, 512));
            // The line end closes the heading.
            Doc::from(format!("{marks} ")).then(title.nowrap_preserving_spaces())
        };
        heading.above(label(&attr.identifier))
    }

    fn div(&self, attr: &Attr, children: &[Block]) -> Doc {
        let (block_options, text_options) = typst_attributes(attr);
        // An unstyled section wrapper dissolves into the heading it starts with.
        if block_options.is_empty()
            && text_options.is_empty()
            && language(attr).is_none()
            && let [Block::Header(level, heading, title), rest @ ..] = children
            && heading.identifier.is_empty()
        {
            let heading = if attr.identifier.is_empty() {
                heading.clone()
            } else {
                Attr {
                    identifier: attr.identifier.clone(),
                    ..heading.clone()
                }
            };
            return self
                .heading(*level, &heading, title)
                .above(self.blocks(rest));
        }
        let options = if block_options.is_empty() {
            String::new()
        } else {
            format!("({})", block_options.join(", "))
        };
        let mut content = Doc::from(format!("#block{options}["));
        if let Some(language) = language(attr) {
            content = content.above(format!("#set text(lang: {});", string(&language)));
        }
        if !text_options.is_empty() {
            content = content.above(format!("#set text({});", text_options.join(" , ")));
        }
        let mut close = Doc::from("]");
        if !attr.identifier.is_empty() {
            close.push(" ");
            close.push(label(&attr.identifier));
        }
        content.above(self.blocks(children)).above(close)
    }

    fn items(&self, items: &[Vec<Block>], marker: &str) -> Doc {
        let separator = if items.iter().all(|item| is_tight(item)) {
            Doc::cr()
        } else {
            Doc::blank()
        };
        join(
            items.iter().map(|item| {
                let content = self.blocks(item).chomp();
                if content.is_empty() {
                    marker.trim_end().into()
                } else {
                    content.hang(marker.len(), marker)
                }
            }),
            &separator,
        )
    }

    fn ordered_list(&self, attributes: ListAttributes, items: &[Vec<Block>]) -> Doc {
        let list = self.items(items, "+ ");
        let is_default = attributes.start == 1
            && matches!(
                (attributes.style, attributes.delimiter),
                (
                    ListNumberStyle::DefaultStyle,
                    ListNumberDelimiter::DefaultDelim
                ) | (ListNumberStyle::Decimal, ListNumberDelimiter::Period)
            );
        if is_default {
            return list.then(Doc::blank());
        }
        let number = match attributes.style {
            ListNumberStyle::LowerRoman => "i",
            ListNumberStyle::UpperRoman => "I",
            ListNumberStyle::LowerAlpha => "a",
            ListNumberStyle::UpperAlpha => "A",
            ListNumberStyle::DefaultStyle | ListNumberStyle::Example | ListNumberStyle::Decimal => {
                "1"
            }
        };
        let numbering = match attributes.delimiter {
            ListNumberDelimiter::DefaultDelim | ListNumberDelimiter::Period => {
                format!("{number}.")
            }
            ListNumberDelimiter::OneParen => format!("{number})"),
            ListNumberDelimiter::TwoParens => format!("({number})"),
        };
        Doc::from("#block[")
            .above(format!(
                "#set enum(numbering: \"{numbering}\", start: {})",
                attributes.start
            ))
            .above(list)
            .above("]")
            .then(Doc::blank())
    }

    fn definition_list(&self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) -> Doc {
        let tight = items
            .iter()
            .all(|(_, definitions)| definitions.iter().all(|blocks| is_tight(blocks)));
        let separator = if tight { Doc::cr() } else { Doc::blank() };
        join(
            items.iter().map(|(term, definitions)| {
                let outer = self.in_term.replace(true);
                let term = self.inlines_with_anchor(term, Position::Inside);
                self.in_term.set(outer);
                let term = term.nowrap_preserving_spaces().inside("/ ", ": ");
                if let [definition] = definitions.as_slice()
                    && let [Block::Plain(inlines)] = definition.as_slice()
                {
                    return term.then(self.inlines(inlines, Position::Inside).nest(4));
                }
                let content = definitions
                    .iter()
                    .map(|blocks| self.blocks(blocks).chomp())
                    .fold(Doc::empty(), Doc::above_blank);
                term.then(Doc::from("#block[").above(content).above("]"))
            }),
            &separator,
        )
        .then(Doc::blank())
    }

    fn figure(&self, attr: &Attr, caption: &Caption, content: &[Block]) -> Doc {
        let body = match content {
            [Block::Plain(inlines) | Block::Para(inlines)]
                if matches!(inlines.as_slice(), [Inline::Image(..)]) =>
            {
                match inlines.first() {
                    Some(Inline::Image(attr, alt, target)) => image(attr, alt, &target.url).into(),
                    _ => Doc::empty(),
                }
            }
            [Block::Plain(inlines)] => self.inlines(inlines, Position::Inside).inside("[", "]"),
            _ => self.blocks(content).inside("[", "]"),
        };
        let caption = Doc::from("caption: [")
            .above(self.blocks(&caption.long).chomp().nest(2))
            .above("]");
        Doc::from("#figure(")
            .then(body.then(",").above(caption).nest(2))
            .above(")")
            .above(label(&attr.identifier))
            .then(Doc::blank())
    }

    fn table(&self, table: &Table) -> Doc {
        let (options, text_options) = typst_attributes(&table.attr);
        let widths: Vec<_> = table.columns.iter().map(|column| column.width).collect();
        let columns = if widths.iter().all(Option::is_none) {
            widths.len().to_string()
        } else {
            let widths: Vec<String> = widths
                .iter()
                .map(|width| match width {
                    Some(width) => {
                        format!("{}%", crate::latex::engine::short_decimal(width * 100.0, 2))
                    }
                    None => "auto".into(),
                })
                .collect();
            format!("({})", widths.join(", "))
        };
        let aligns: String = table
            .columns
            .iter()
            .map(|column| format!("{},", alignment(column.alignment)))
            .collect();
        let mut content =
            Doc::from(format!("columns: {columns},")).above(format!("align: ({aligns}),"));
        for option in options {
            content = content.above(format!("{option},"));
        }
        if !table.head.rows.is_empty() {
            content = content
                .above(self.section("header", &table.head.rows))
                .above("table.hline(),");
        }
        for body in &table.bodies {
            if !body.intermediate_head.is_empty() {
                content = content
                    .above(self.rows(&body.intermediate_head))
                    .above("table.hline(),");
            }
            content = content.above(self.rows(&body.body_rows));
        }
        if !table.foot.rows.is_empty() {
            content = content
                .above("table.hline(),")
                .above(self.section("footer", &table.foot.rows));
        }
        let mut settings = String::new();
        if !text_options.is_empty() {
            settings = format!("set text({});", text_options.join(" , "));
        }
        let in_figure = !table
            .attr
            .classes
            .iter()
            .any(|class| class == "typst:no-figure");
        if !in_figure {
            let open = if settings.is_empty() {
                "#table(".to_owned()
            } else {
                format!("#{{{settings}table(")
            };
            let close = if settings.is_empty() { ")" } else { ")}" };
            return Doc::from(open)
                .above(content.nest(2))
                .above(close)
                .then(Doc::blank());
        }
        let open = if settings.is_empty() {
            "align(center)[#table(".to_owned()
        } else {
            format!("align(center)[#{settings}#table(")
        };
        let mut figure = Doc::from(open).above(content.nest(2)).above(")]");
        if !table.caption.long.is_empty() {
            figure = figure.above(
                self.blocks_inline(&table.caption.long)
                    .inside(", caption: [", "]"),
            );
        }
        Doc::from("#figure(")
            .above(figure.above(", kind: table").above(")").nest(2))
            .above(label(&table.attr.identifier))
            .then(Doc::blank())
    }

    /// Content between brackets: a lone line stays on the line of its
    /// brackets.
    fn blocks_inline(&self, blocks: &[Block]) -> Doc {
        match blocks {
            [Block::Plain(inlines)] => self.paragraph(inlines),
            _ => self.blocks(blocks),
        }
    }

    fn section(&self, name: &str, rows: &[Row]) -> Doc {
        self.rows(rows)
            .nest(2)
            .inside(format!("table.{name}("), "),")
    }

    fn rows(&self, rows: &[Row]) -> Doc {
        join(
            rows.iter().map(|row| {
                join(row.cells.iter().map(|cell| self.cell(cell)), &", ".into()).then(",")
            }),
            &Doc::cr(),
        )
    }

    fn cell(&self, cell: &Cell) -> Doc {
        let (options, text_options) = typst_attributes(&cell.attr);
        let mut arguments = Vec::new();
        if cell.alignment != Alignment::Default {
            arguments.push(format!("align: {}", alignment(cell.alignment)));
        }
        if cell.row_span > 1 {
            arguments.push(format!("rowspan: {}", cell.row_span));
        }
        if cell.column_span > 1 {
            arguments.push(format!("colspan: {}", cell.column_span));
        }
        arguments.extend(options);
        let mut content = self.blocks_inline(&cell.blocks);
        if !text_options.is_empty() {
            content = Doc::from(format!("#set text({}); ", text_options.join(" , "))).then(content);
        }
        if matches!(
            cell.blocks.last(),
            Some(Block::Header(_, attr, _)) if attr.identifier.is_empty()
        ) {
            content = content.then(Doc::cr());
        }
        let open = if arguments.is_empty() {
            "[".to_owned()
        } else {
            format!("table.cell({})[", arguments.join(", "))
        };
        content.inside(open, "]")
    }

    fn inlines(&self, inlines: &[Inline], start: Position) -> Doc {
        let mut result = Doc::empty();
        let mut position = start;
        for inline in inlines {
            result.push(self.inline(inline, position));
            // A space pairs with one thing after it, even if that is a space.
            position = match inline {
                Inline::Space | Inline::SoftBreak | Inline::LineBreak
                    if position != Position::AfterSpace =>
                {
                    Position::AfterSpace
                }
                _ => Position::Inside,
            };
        }
        result
    }

    fn inline(&self, inline: &Inline, position: Position) -> Doc {
        match inline {
            Inline::Str(text) => {
                let escaped = escape(text, position, self.smart, self.in_term.get());
                string_text(text, position, &escaped)
            }
            Inline::Space => Doc::space(),
            Inline::SoftBreak => match self.wrap {
                WrapMode::Preserve => Doc::cr(),
                WrapMode::Auto | WrapMode::None => Doc::space(),
            },
            Inline::LineBreak => Doc::space().then("\\").then(Doc::space()),
            Inline::Emph(children) => self.function("emph", children),
            Inline::Strong(children) => self.function("strong", children),
            Inline::Underline(children) => self.function("underline", children),
            Inline::Strikeout(children) => self.function("strike", children),
            Inline::Superscript(children) => self.function("super", children),
            Inline::Subscript(children) => self.function("sub", children),
            Inline::SmallCaps(children) => self.function("smallcaps", children),
            Inline::Quoted(kind, children) => {
                let (open, close) = match (kind, self.smart) {
                    (QuoteType::DoubleQuote, true) => ("\"", "\""),
                    (QuoteType::SingleQuote, true) => ("'", "'"),
                    (kind, false) => crate::plain::quotation_marks(*kind),
                };
                self.inlines_with_anchor(children, Position::Inside)
                    .inside(open, close)
            }
            Inline::Cite(_, children) if !self.citations => {
                self.inlines(children, Position::Inside)
            }
            Inline::Cite(citations, _) => {
                concat(citations.iter().map(|citation| self.citation(citation)))
            }
            Inline::Code(attr, text) if self.styles_tokens() => {
                let lines = token_lines(self.tokens(attr, text), text);
                Doc::from(
                    lines
                        .iter()
                        .map(|line| token_calls(line))
                        .collect::<String>(),
                )
            }
            Inline::Code(attr, text) => Doc::text(&match self.language(attr) {
                Some(language) => format!("#raw(lang:{}, {})", string(language), string(text)),
                None if text.contains('`') => format!("#raw({})", string(text)),
                None => format!("`{text}`"),
            }),
            Inline::Math(kind, source) => math(*kind, source, &self.unconverted_math),
            Inline::RawInline(format, text) if format == "typst" => Doc::text(text),
            Inline::RawInline(..) => Doc::empty(),
            Inline::Link(attr, children, target) => {
                let is_reference = attr
                    .key_values
                    .iter()
                    .any(|(key, value)| key == "reference-type" && value == "ref");
                match target.url.strip_prefix('#') {
                    Some(identifier) if is_reference => {
                        let identifier = crate::latex::escape::percent_decode(identifier);
                        if identifier.is_empty() || is_plain_label(&identifier) {
                            format!("@{identifier}").into()
                        } else {
                            format!("#ref(label({}))", string(&identifier)).into()
                        }
                    }
                    _ => self.link(children, &target.url),
                }
            }
            Inline::Image(attr, alt, target) => {
                Doc::text(&format!("#box({})", image(attr, alt, &target.url)))
            }
            Inline::Note(content) => self.blocks(content).chomp().inside("#footnote[", "]"),
            Inline::Span(attr, children) => self.span(attr, children, position),
        }
    }

    fn function(&self, name: &str, children: &[Inline]) -> Doc {
        self.inlines_with_anchor(children, Position::ContentStart)
            .inside(format!("#{name}["), "]")
    }

    fn span(&self, attr: &Attr, children: &[Inline], position: Position) -> Doc {
        let mut text_options: Vec<String> = Vec::new();
        if let Some(language) = language(attr) {
            text_options.push(format!("lang: {}", string(&language)));
        }
        text_options.extend(typst_attributes(attr).1);
        let has_mark = attr.classes.iter().any(|class| class == "mark");
        let start = if has_mark || !text_options.is_empty() {
            Position::ContentStart
        } else if position == Position::AfterSpace {
            Position::Inside
        } else {
            position
        };
        let mut content = self.inlines_with_anchor(children, start);
        if !text_options.is_empty() {
            content = content.inside(format!("#text({})[", text_options.join(", ")), "]");
        }
        if has_mark {
            content = content.inside("#highlight[", "]");
        }
        content.then(label(&attr.identifier))
    }

    fn link(&self, children: &[Inline], target: &str) -> Doc {
        let destination = match target.strip_prefix('#') {
            Some("") => String::new(),
            Some(identifier) => {
                let identifier = crate::latex::escape::percent_decode(identifier);
                if is_plain_label(&identifier) {
                    format!("<{identifier}>")
                } else {
                    format!("label({})", string(&identifier))
                }
            }
            None => string(target),
        };
        let open = format!("#link({destination})");
        if let [Inline::Str(text)] = children
            && text == target
        {
            return open.into();
        }
        self.inlines_with_anchor(children, Position::Inside)
            .nowrap()
            .inside(format!("{open}["), "]")
    }

    fn citation(&self, citation: &Citation) -> Doc {
        let suffix = trim_leading_comma(&citation.suffix);
        let supplement = self.inlines_with_anchor(&suffix, Position::Inside);
        let plain_label = citation.id.is_empty() || is_plain_label(&citation.id);
        let key = if plain_label {
            format!("<{}>", citation.id)
        } else {
            format!("label({})", string(&citation.id))
        };
        let form = match citation.mode {
            CitationMode::NormalCitation => None,
            CitationMode::AuthorInText => Some("prose"),
            CitationMode::SuppressAuthor => Some("year"),
        };
        if form.is_none() && plain_label {
            let cite = Doc::from(format!("@{}", citation.id));
            return if supplement.is_empty() {
                cite
            } else {
                cite.then(supplement.inside("[", "]"))
            };
        }
        let mut call = Doc::from(format!("#cite({key}"));
        if let Some(form) = form {
            call.push(format!(", form: \"{form}\""));
        }
        if !supplement.is_empty() {
            call.push(supplement.inside(", supplement: [", "]"));
        }
        call.push(")");
        if citation.mode == CitationMode::SuppressAuthor {
            call.inside("(", ")")
        } else {
            call
        }
    }
}

fn trim_leading_comma(suffix: &[Inline]) -> Vec<Inline> {
    let mut suffix = suffix.to_vec();
    if let Some(Inline::Str(text)) = suffix.first_mut()
        && let Some(rest) = text.strip_prefix(',')
    {
        *text = rest.to_owned();
        if text.is_empty() {
            suffix.remove(0);
        }
        while matches!(suffix.first(), Some(Inline::Space)) {
            suffix.remove(0);
        }
    }
    suffix
}

fn math(kind: MathType, source: &str, unconverted_math: &UnconvertedMath) -> Doc {
    let is_display = kind == MathType::DisplayMath;
    match crate::texmath::typst::from_tex(source) {
        Ok(formula) => {
            let formula = if is_display {
                format!("$ {formula} $")
            } else {
                format!("${formula}$")
            };
            Doc::text(&formula)
        }
        Err(reason) => {
            unconverted_math.record(source, reason);
            let mark = if is_display { "$$" } else { "$" };
            Doc::text(&escape(
                &format!("{mark}{source}{mark}"),
                Position::Inside,
                true,
                false,
            ))
        }
    }
}

/// Whether list items of this shape need no blank lines between them.
fn is_tight(item: &[Block]) -> bool {
    match item.first() {
        None | Some(Block::Plain(_)) => true,
        Some(Block::BulletList(items) | Block::OrderedList(_, items)) => {
            items.iter().all(|item| is_tight(item))
        }
        Some(_) => false,
    }
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|ch| ch != '`').map(str::len).max().unwrap_or(0)
}

fn alignment(alignment: Alignment) -> &'static str {
    match alignment {
        Alignment::Default => "auto",
        Alignment::Left => "left",
        Alignment::Right => "right",
        Alignment::Center => "center",
    }
}

fn language(attr: &Attr) -> Option<String> {
    attr.key_values
        .iter()
        .find(|(key, _)| key == "lang")
        .and_then(|(_, tag)| primary_language(tag))
}

/// The language that a tag starts with, or `None` when it cannot be one.
fn primary_language(tag: &str) -> Option<String> {
    tag.split(['-', '_', '\\'])
        .next()
        .filter(|primary| {
            (2..=8).contains(&primary.len())
                && primary.bytes().all(|byte| byte.is_ascii_alphabetic())
        })
        .map(str::to_ascii_lowercase)
}

/// Arguments given as `typst:` attributes: those for the element itself and
/// those for the text in it.
fn typst_attributes(attr: &Attr) -> (Vec<String>, Vec<String>) {
    let mut element = Vec::new();
    let mut text = Vec::new();
    for (key, value) in &attr.key_values {
        if !is_literal_argument(key, value) {
            continue;
        }
        if let Some(name) = key.strip_prefix("typst:text:") {
            text.push(format!("{name}: {value}"));
        } else if let Some(name) = key.strip_prefix("typst:") {
            element.push(format!("{name}: {value}"));
        }
    }
    (element, text)
}

/// Whether an attribute is only a literal or a color. Anything else could run
/// code, such as reading a file, when the output is compiled.
fn is_literal_argument(key: &str, value: &str) -> bool {
    const CONSTRUCTORS: &[&str] = &["rgb", "luma", "cmyk", "oklab", "oklch"];
    let is_name = key
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || "-_:".contains(ch));
    let is_plain = value
        .chars()
        .all(|ch| ch.is_alphanumeric() || " .,%+-_:()\"#".contains(ch));
    let calls_are_known = value.match_indices('(').all(|(index, _)| {
        let name = value[..index]
            .rsplit(|ch: char| !(ch.is_alphanumeric() || ch == '-' || ch == '_'))
            .next()
            .unwrap_or_default();
        name.is_empty() && !value[..index].ends_with(char::is_whitespace)
            || CONSTRUCTORS.contains(&name)
    });
    is_name && is_plain && calls_are_known
}

/// Whether a label can stand between angle brackets: Typst takes the characters
/// that continue an identifier, and a few more.
fn is_plain_label(identifier: &str) -> bool {
    static LABEL: std::sync::LazyLock<regex_automata::meta::Regex> =
        std::sync::LazyLock::new(|| {
            // Newer versions of Unicode add the two zero-width joiners.
            regex_automata::meta::Regex::new(r"^[\p{XID_Continue}\x{200C}\x{200D}:.-]+$")
                .expect("the pattern is valid")
        });
    LABEL.is_match(identifier)
}

fn label(identifier: &str) -> Doc {
    let identifier = crate::latex::escape::percent_decode(identifier);
    if identifier.is_empty() {
        Doc::empty()
    } else if is_plain_label(&identifier) {
        format!("<{identifier}>").into()
    } else {
        format!("#label({})", string(&identifier)).into()
    }
}

fn typst_image_source(target: &str) -> String {
    if let Some(data) = target.strip_prefix("data:") {
        let Some((metadata, payload)) = data.split_once(',') else {
            let is_svg = data == "image/svg+xml";
            return if is_svg { "bytes(\"\")" } else { "bytes(())" }.to_owned();
        };
        let bytes = if metadata
            .split(';')
            .any(|parameter| parameter.eq_ignore_ascii_case("base64"))
        {
            decode_data_uri_base64(payload)
        } else if let Some(bytes) = decode_data_uri_bytes(payload) {
            bytes
        } else {
            return string(target);
        };
        // An SVG image is text, and stays readable.
        if metadata.strip_suffix(";base64").unwrap_or(metadata) == "image/svg+xml"
            && let Ok(text) = std::str::from_utf8(&bytes)
        {
            return format!("bytes({})", string(text));
        }
        let bytes = bytes
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(",");
        return format!("bytes(({bytes}))");
    }
    let target = if target.contains(':') {
        target.to_owned()
    } else {
        crate::latex::escape::percent_decode(target)
    };
    string(&target)
}

fn decode_data_uri_base64(payload: &str) -> Vec<u8> {
    let mut encoded: String = payload
        .chars()
        .filter(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '/' | '=')
        })
        .collect();
    let padding = (4 - encoded.len() % 4) % 4;
    encoded.push_str(&"=".repeat(padding));
    let decoder = base64::engine::general_purpose::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::general_purpose::GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );
    base64::Engine::decode(&decoder, encoded).unwrap_or_default()
}

fn decode_data_uri_bytes(payload: &str) -> Option<Vec<u8>> {
    let encoded = payload.as_bytes();
    let mut decoded = Vec::with_capacity(encoded.len());
    let mut index = 0;
    while index < encoded.len() {
        if encoded[index] == b'%' {
            let high = hex_digit(*encoded.get(index + 1)?)?;
            let low = hex_digit(*encoded.get(index + 2)?)?;
            decoded.push(high << 4 | low);
            index += 3;
        } else {
            decoded.push(encoded[index]);
            index += 1;
        }
    }
    Some(decoded)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn image(attr: &Attr, alt: &[Inline], target: &str) -> String {
    let source = typst_image_source(target);
    let mut arguments = vec![source];
    for name in ["height", "width"] {
        let value = attr
            .key_values
            .iter()
            .find(|(key, _)| key == name)
            .and_then(|(_, value)| dimension(value));
        if let Some(value) = value {
            arguments.push(format!("{name}: {value}"));
        }
    }
    let alt_attribute = attr.key_values.iter().find(|(key, _)| key == "alt");
    let alt_text = alt_attribute.map_or_else(
        || crate::layout::blocks::stringify(alt),
        |(_, value)| value.clone(),
    );
    let include_alt = alt_attribute.map_or(!alt.is_empty(), |(_, value)| !value.is_empty());
    if include_alt {
        arguments.push(format!("alt: {}", string(&alt_text)));
    }
    format!("image({})", arguments.join(", "))
}

fn dimension(value: &str) -> Option<String> {
    let split = value
        .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(split);
    let number: f64 = number.parse().ok().filter(|number: &f64| *number < 1e6)?;
    let decimal = |number: f64| crate::latex::engine::short_decimal(number, 5);
    match unit.trim() {
        "%" => {
            let percent = decimal(number);
            Some(if percent.contains('.') {
                format!("{percent}%")
            } else {
                format!("{percent}.0%")
            })
        }
        "" | "px" => Some(format!("{}in", decimal(number.trunc() / 96.0))),
        unit @ ("in" | "cm" | "mm" | "pt" | "em") => Some(format!("{}{unit}", decimal(number))),
        "inch" => Some(format!("{}in", decimal(number))),
        "pc" => Some(format!("{}pt", decimal(number * 12.0))),
        _ => None,
    }
}

/// Escaped text that must not turn into markup where the line happens to break.
fn string_text(text: &str, position: Position, escaped: &str) -> Doc {
    let starts_markup = text.starts_with(['-', '+', '=', '/']);
    let starts_number = text
        .strip_suffix('.')
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()));
    if escaped.starts_with('\\') || !(starts_markup || starts_number) {
        return Doc::text(escaped);
    }
    if position == Position::ContentStart {
        return Doc::text(&format!("\\{escaped}"));
    }
    Doc::after_break("\\").then(Doc::text(escaped))
}

/// `in_term` protects colons, which end the term of a definition.
fn escape(text: &str, position: Position, smart: bool, in_term: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous = None;
    let is_single = text.chars().nth(1).is_none();
    for ch in text.chars() {
        let is_first = previous.is_none();
        let needs_escape = match ch {
            '#' | '$' | '\\' | '`' | '_' | '*' | '~' | '@' | '<' | '>' | '[' | ']' => true,
            '"' | '\'' => smart,
            '(' | ';' => is_first && position != Position::AfterSpace || is_first && ch == ';',
            '.' => is_first && !is_single || smart && previous == Some('.'),
            '-' | '?' => smart && previous == Some('-'),
            '/' => previous == Some('/'),
            ':' => in_term,
            _ => false,
        };
        match ch {
            '\u{a0}' => out.push('~'),
            '\u{2013}' if smart => out.push_str("--"),
            '\u{2014}' if smart => out.push_str("---"),
            '\u{2019}' if smart => out.push('\''),
            _ => {
                if needs_escape {
                    out.push('\\');
                }
                out.push(ch);
            }
        }
        previous = Some(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::is_literal_argument;

    #[test]
    fn attributes_cannot_carry_code() {
        for value in ["red", "8pt", "rgb(\"#ff0000\")", "(1pt, 2pt)", "50%"] {
            assert!(is_literal_argument("typst:fill", value), "{value}");
        }
        for value in [
            "read(\"/etc/passwd\")",
            "read (\"/etc/passwd\")",
            "rgb(read(\"x\"))",
            "none)[#include \"x\"]",
            "{1}",
        ] {
            assert!(!is_literal_argument("typst:fill", value), "{value}");
        }
        assert!(!is_literal_argument("typst:a(b", "1"));
    }
}
