//! Writer for Pandoc's `native` format, the Haskell syntax of the document.
//!
//! The native reader lives in [`reader`].
mod east_asian;
mod haskell;
mod pretty;
pub mod reader;

pub use reader::NativeReader;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::xml_doc::haskell_double;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, DiagnosticCode, Document,
    Inline, ListNumberDelimiter, ListNumberStyle, MathType, MetaValue, QuoteType, Row, Table,
    Target,
};
use folio_core::resource::ConversionContext;
use pretty::Doc;
use std::collections::BTreeMap;

pub struct NativeWriter;

impl Writer for NativeWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if let Some(diagnostic) =
            context
                .validate_document(document)
                .into_iter()
                .find(|diagnostic| {
                    matches!(
                        diagnostic.code,
                        DiagnosticCode::NestingLimitExceeded | DiagnosticCode::NodeLimitExceeded
                    )
                })
        {
            return Err(FormatError::new("native", diagnostic.to_string()));
        }
        let body = blocks(&document.blocks);
        let doc = if options.standalone {
            let metadata = Doc::record("Meta", vec![("unMeta", map(&document.metadata))]);
            Doc::constructor("Pandoc", vec![metadata, body])
        } else {
            body
        };
        // In a standalone document Pandoc's layout keeps one more column free.
        let mut output = doc.render(options.columns, usize::from(options.standalone));
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("native", format!("failed writing output: {error}")))
    }
}

/// A table without a wrapped line.
pub(crate) fn table_line(table: &Table) -> String {
    self::table(table).render(usize::MAX, 0)
}

/// Inline text without a wrapped line.
pub(crate) fn inline_line(inline: &Inline) -> String {
    self::inline(inline).render(usize::MAX, 0)
}

/// A constructor that is itself an argument needs parentheses.
fn argument<'a>(name: &'static str, arguments: Vec<Doc<'a>>) -> Doc<'a> {
    Doc::constructor(name, arguments).parenthesized()
}

fn string<'a>(value: &str) -> Doc<'a> {
    Doc::text(quoted(value))
}

fn number<'a>(value: i64) -> Doc<'a> {
    Doc::text(value.to_string())
}

/// A number as constructor argument, where a sign needs parentheses.
fn number_argument<'a>(value: i64) -> Doc<'a> {
    if value < 0 {
        Doc::text(format!("({value})"))
    } else {
        number(value)
    }
}

fn blocks<'a>(blocks: &'a [Block]) -> Doc<'a> {
    Doc::list_of(blocks, block)
}

fn inlines<'a>(inlines: &'a [Inline]) -> Doc<'a> {
    Doc::list_of(inlines, inline)
}

fn items<'a>(items: &'a [Vec<Block>]) -> Doc<'a> {
    Doc::list_of(items, |item| blocks(item))
}

fn map<'a>(values: &'a BTreeMap<String, MetaValue>) -> Doc<'a> {
    let entries = values
        .iter()
        .map(|(key, value)| Doc::tuple(vec![string(key), metadata(value)]))
        .collect();
    Doc::constructor("fromList", vec![Doc::list(entries)])
}

fn metadata<'a>(value: &'a MetaValue) -> Doc<'a> {
    match value {
        MetaValue::Map(values) => Doc::constructor("MetaMap", vec![map(values).parenthesized()]),
        MetaValue::List(values) => Doc::constructor(
            "MetaList",
            vec![Doc::list(values.iter().map(metadata).collect())],
        ),
        MetaValue::Bool(value) => Doc::constructor(
            "MetaBool",
            vec![Doc::text(if *value { "True" } else { "False" })],
        ),
        MetaValue::String(value) => Doc::constructor("MetaString", vec![string(value)]),
        MetaValue::Inlines(value) => Doc::constructor("MetaInlines", vec![inlines(value)]),
        MetaValue::Blocks(value) => Doc::constructor("MetaBlocks", vec![blocks(value)]),
    }
}

fn attributes<'a>(attr: &Attr) -> Doc<'a> {
    Doc::tuple(vec![
        string(&attr.identifier),
        Doc::list(attr.classes.iter().map(|class| string(class)).collect()),
        Doc::list(
            attr.key_values
                .iter()
                .map(|(key, value)| Doc::tuple(vec![string(key), string(value)]))
                .collect(),
        ),
    ])
}

fn target<'a>(target: &Target) -> Doc<'a> {
    Doc::tuple(vec![string(&target.url), string(&target.title)])
}

fn format<'a>(name: &str) -> Doc<'a> {
    argument("Format", vec![string(name)])
}

fn block<'a>(block: &'a Block) -> Doc<'a> {
    match block {
        Block::Plain(children) => Doc::constructor("Plain", vec![inlines(children)]),
        Block::Para(children) => Doc::constructor("Para", vec![inlines(children)]),
        Block::LineBlock(lines) => {
            Doc::constructor("LineBlock", vec![Doc::list_of(lines, |line| inlines(line))])
        }
        Block::CodeBlock(attr, code) => {
            Doc::constructor("CodeBlock", vec![attributes(attr), string(code)])
        }
        Block::RawBlock(name, markup) => {
            Doc::constructor("RawBlock", vec![format(name), string(markup)])
        }
        Block::BlockQuote(children) => Doc::constructor("BlockQuote", vec![blocks(children)]),
        Block::OrderedList(style, list) => {
            let attributes = Doc::tuple(vec![
                number(style.start),
                Doc::text(match style.style {
                    ListNumberStyle::DefaultStyle => "DefaultStyle",
                    ListNumberStyle::Example => "Example",
                    ListNumberStyle::Decimal => "Decimal",
                    ListNumberStyle::LowerRoman => "LowerRoman",
                    ListNumberStyle::UpperRoman => "UpperRoman",
                    ListNumberStyle::LowerAlpha => "LowerAlpha",
                    ListNumberStyle::UpperAlpha => "UpperAlpha",
                }),
                Doc::text(match style.delimiter {
                    ListNumberDelimiter::DefaultDelim => "DefaultDelim",
                    ListNumberDelimiter::Period => "Period",
                    ListNumberDelimiter::OneParen => "OneParen",
                    ListNumberDelimiter::TwoParens => "TwoParens",
                }),
            ]);
            Doc::constructor("OrderedList", vec![attributes, items(list)])
        }
        Block::BulletList(list) => Doc::constructor("BulletList", vec![items(list)]),
        Block::DefinitionList(list) => {
            let entries = Doc::list_of(list, |(term, definitions)| {
                Doc::tuple(vec![inlines(term), items(definitions)])
            });
            Doc::constructor("DefinitionList", vec![entries])
        }
        Block::Header(level, attr, title) => Doc::constructor(
            "Header",
            vec![number_argument(*level), attributes(attr), inlines(title)],
        ),
        Block::HorizontalRule => Doc::text("HorizontalRule"),
        Block::Table(table) => self::table(table),
        Block::Figure(attr, caption, content) => Doc::constructor(
            "Figure",
            vec![attributes(attr), self::caption(caption), blocks(content)],
        ),
        Block::Div(attr, children) => {
            Doc::constructor("Div", vec![attributes(attr), blocks(children)])
        }
    }
}

fn caption<'a>(caption: &'a Caption) -> Doc<'a> {
    let short = match &caption.short {
        Some(short) => argument("Just", vec![inlines(short)]),
        None => Doc::text("Nothing"),
    };
    argument("Caption", vec![short, blocks(&caption.long)])
}

fn table<'a>(table: &'a Table) -> Doc<'a> {
    let columns = Doc::list_of(&table.columns, |column| {
        let width = match column.width {
            Some(width) => Doc::constructor("ColWidth", vec![Doc::text(haskell_double(width))]),
            None => Doc::text("ColWidthDefault"),
        };
        Doc::tuple(vec![alignment(column.alignment), width])
    });
    let bodies = Doc::list_of(&table.bodies, |body| {
        Doc::constructor(
            "TableBody",
            vec![
                attributes(&body.attr),
                argument(
                    "RowHeadColumns",
                    vec![number_argument(body.row_head_columns)],
                ),
                rows(&body.intermediate_head),
                rows(&body.body_rows),
            ],
        )
    });
    Doc::constructor(
        "Table",
        vec![
            attributes(&table.attr),
            caption(&table.caption),
            columns,
            argument(
                "TableHead",
                vec![attributes(&table.head.attr), rows(&table.head.rows)],
            ),
            bodies,
            argument(
                "TableFoot",
                vec![attributes(&table.foot.attr), rows(&table.foot.rows)],
            ),
        ],
    )
}

fn rows<'a>(rows: &'a [Row]) -> Doc<'a> {
    Doc::list_of(rows, |row| {
        let cells = Doc::list_of(&row.cells, cell);
        Doc::constructor("Row", vec![attributes(&row.attr), cells])
    })
}

fn cell<'a>(cell: &'a Cell) -> Doc<'a> {
    Doc::constructor(
        "Cell",
        vec![
            attributes(&cell.attr),
            alignment(cell.alignment),
            argument("RowSpan", vec![number_argument(cell.row_span)]),
            argument("ColSpan", vec![number_argument(cell.column_span)]),
            blocks(&cell.blocks),
        ],
    )
}

fn alignment<'a>(alignment: Alignment) -> Doc<'a> {
    Doc::text(match alignment {
        Alignment::Default => "AlignDefault",
        Alignment::Left => "AlignLeft",
        Alignment::Right => "AlignRight",
        Alignment::Center => "AlignCenter",
    })
}

fn inline<'a>(inline: &'a Inline) -> Doc<'a> {
    match inline {
        Inline::Str(text) => Doc::constructor("Str", vec![string(text)]),
        Inline::Emph(children) => Doc::constructor("Emph", vec![inlines(children)]),
        Inline::Underline(children) => Doc::constructor("Underline", vec![inlines(children)]),
        Inline::Strong(children) => Doc::constructor("Strong", vec![inlines(children)]),
        Inline::Strikeout(children) => Doc::constructor("Strikeout", vec![inlines(children)]),
        Inline::Superscript(children) => Doc::constructor("Superscript", vec![inlines(children)]),
        Inline::Subscript(children) => Doc::constructor("Subscript", vec![inlines(children)]),
        Inline::SmallCaps(children) => Doc::constructor("SmallCaps", vec![inlines(children)]),
        Inline::Quoted(kind, children) => {
            let kind = match kind {
                QuoteType::SingleQuote => "SingleQuote",
                QuoteType::DoubleQuote => "DoubleQuote",
            };
            Doc::constructor("Quoted", vec![Doc::text(kind), inlines(children)])
        }
        Inline::Cite(citations, children) => Doc::constructor(
            "Cite",
            vec![
                Doc::list(citations.iter().map(citation).collect()),
                inlines(children),
            ],
        ),
        Inline::Code(attr, code) => Doc::constructor("Code", vec![attributes(attr), string(code)]),
        Inline::Space => Doc::text("Space"),
        Inline::SoftBreak => Doc::text("SoftBreak"),
        Inline::LineBreak => Doc::text("LineBreak"),
        Inline::Math(kind, source) => {
            let kind = match kind {
                MathType::DisplayMath => "DisplayMath",
                MathType::InlineMath => "InlineMath",
            };
            Doc::constructor("Math", vec![Doc::text(kind), string(source)])
        }
        Inline::RawInline(name, markup) => {
            Doc::constructor("RawInline", vec![format(name), string(markup)])
        }
        Inline::Link(attr, children, address) => Doc::constructor(
            "Link",
            vec![attributes(attr), inlines(children), target(address)],
        ),
        Inline::Image(attr, children, address) => Doc::constructor(
            "Image",
            vec![attributes(attr), inlines(children), target(address)],
        ),
        Inline::Note(content) => Doc::constructor("Note", vec![blocks(content)]),
        Inline::Span(attr, children) => {
            Doc::constructor("Span", vec![attributes(attr), inlines(children)])
        }
    }
}

fn citation<'a>(citation: &'a Citation) -> Doc<'a> {
    Doc::record(
        "Citation",
        vec![
            ("citationId", string(&citation.id)),
            ("citationPrefix", inlines(&citation.prefix)),
            ("citationSuffix", inlines(&citation.suffix)),
            (
                "citationMode",
                Doc::text(match citation.mode {
                    CitationMode::AuthorInText => "AuthorInText",
                    CitationMode::SuppressAuthor => "SuppressAuthor",
                    CitationMode::NormalCitation => "NormalCitation",
                }),
            ),
            ("citationNoteNum", number(citation.note_number)),
            ("citationHash", number(citation.hash)),
        ],
    )
}

/// A Haskell string literal.
pub fn quoted(value: &str) -> String {
    let mut output = String::from("\"");
    let mut characters = value.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            ' '..='~' => output.push(character),
            _ => {
                output.push('\\');
                if let Some(name) = control_escape(character) {
                    output.push_str(name);
                    // `SO` followed by `H` would read as `SOH`.
                    if name == "SO" && characters.peek() == Some(&'H') {
                        output.push_str("\\&");
                    }
                } else {
                    output.push_str(&u32::from(character).to_string());
                    if characters.peek().is_some_and(char::is_ascii_digit) {
                        output.push_str("\\&");
                    }
                }
            }
        }
    }
    output.push('"');
    output
}

/// The text of a literal that [`quoted`] wrote.
pub fn unquoted(literal: &str) -> Option<String> {
    haskell::string_literal(literal)
}

fn control_escape(character: char) -> Option<&'static str> {
    Some(match character {
        '\0' => "NUL",
        '\u{1}' => "SOH",
        '\u{2}' => "STX",
        '\u{3}' => "ETX",
        '\u{4}' => "EOT",
        '\u{5}' => "ENQ",
        '\u{6}' => "ACK",
        '\u{7}' => "a",
        '\u{8}' => "b",
        '\u{9}' => "t",
        '\n' => "n",
        '\u{b}' => "v",
        '\u{c}' => "f",
        '\r' => "r",
        '\u{e}' => "SO",
        '\u{f}' => "SI",
        '\u{10}' => "DLE",
        '\u{11}' => "DC1",
        '\u{12}' => "DC2",
        '\u{13}' => "DC3",
        '\u{14}' => "DC4",
        '\u{15}' => "NAK",
        '\u{16}' => "SYN",
        '\u{17}' => "ETB",
        '\u{18}' => "CAN",
        '\u{19}' => "EM",
        '\u{1a}' => "SUB",
        '\u{1b}' => "ESC",
        '\u{1c}' => "FS",
        '\u{1d}' => "GS",
        '\u{1e}' => "RS",
        '\u{1f}' => "US",
        '\u{7f}' => "DEL",
        _ => return None,
    })
}
