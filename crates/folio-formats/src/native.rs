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

/// A constructor that is itself an argument needs parentheses.
fn argument(name: &str, arguments: Vec<Doc>) -> Doc {
    Doc::constructor(name, arguments).parenthesized()
}

fn string(value: &str) -> Doc {
    Doc::text(quoted(value))
}

fn number(value: i64) -> Doc {
    Doc::text(value.to_string())
}

/// A number as constructor argument, where a sign needs parentheses.
fn number_argument(value: i64) -> Doc {
    if value < 0 {
        Doc::text(format!("({value})"))
    } else {
        number(value)
    }
}

fn blocks(blocks: &[Block]) -> Doc {
    Doc::list(blocks.iter().map(block).collect())
}

fn inlines(inlines: &[Inline]) -> Doc {
    Doc::list(inlines.iter().map(inline).collect())
}

fn items(items: &[Vec<Block>]) -> Doc {
    Doc::list(items.iter().map(|item| blocks(item)).collect())
}

fn map(values: &BTreeMap<String, MetaValue>) -> Doc {
    let entries = values
        .iter()
        .map(|(key, value)| Doc::tuple(vec![string(key), metadata(value)]))
        .collect();
    Doc::constructor("fromList", vec![Doc::list(entries)])
}

fn metadata(value: &MetaValue) -> Doc {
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

fn attributes(attr: &Attr) -> Doc {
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

fn target(target: &Target) -> Doc {
    Doc::tuple(vec![string(&target.url), string(&target.title)])
}

fn format(name: &str) -> Doc {
    argument("Format", vec![string(name)])
}

fn block(block: &Block) -> Doc {
    match block {
        Block::Plain(children) => Doc::constructor("Plain", vec![inlines(children)]),
        Block::Para(children) => Doc::constructor("Para", vec![inlines(children)]),
        Block::LineBlock(lines) => Doc::constructor(
            "LineBlock",
            vec![Doc::list(lines.iter().map(|line| inlines(line)).collect())],
        ),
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
            let entries = list
                .iter()
                .map(|(term, definitions)| Doc::tuple(vec![inlines(term), items(definitions)]))
                .collect();
            Doc::constructor("DefinitionList", vec![Doc::list(entries)])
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

fn caption(caption: &Caption) -> Doc {
    let short = match &caption.short {
        Some(short) => argument("Just", vec![inlines(short)]),
        None => Doc::text("Nothing"),
    };
    argument("Caption", vec![short, blocks(&caption.long)])
}

fn table(table: &Table) -> Doc {
    let columns = table
        .columns
        .iter()
        .map(|column| {
            let width = match column.width {
                Some(width) => Doc::constructor("ColWidth", vec![Doc::text(haskell_double(width))]),
                None => Doc::text("ColWidthDefault"),
            };
            Doc::tuple(vec![alignment(column.alignment), width])
        })
        .collect();
    let bodies = table
        .bodies
        .iter()
        .map(|body| {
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
        })
        .collect();
    Doc::constructor(
        "Table",
        vec![
            attributes(&table.attr),
            caption(&table.caption),
            Doc::list(columns),
            argument(
                "TableHead",
                vec![attributes(&table.head.attr), rows(&table.head.rows)],
            ),
            Doc::list(bodies),
            argument(
                "TableFoot",
                vec![attributes(&table.foot.attr), rows(&table.foot.rows)],
            ),
        ],
    )
}

fn rows(rows: &[Row]) -> Doc {
    Doc::list(
        rows.iter()
            .map(|row| {
                let cells = Doc::list(row.cells.iter().map(cell).collect());
                Doc::constructor("Row", vec![attributes(&row.attr), cells])
            })
            .collect(),
    )
}

fn cell(cell: &Cell) -> Doc {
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

fn alignment(alignment: Alignment) -> Doc {
    Doc::text(match alignment {
        Alignment::Default => "AlignDefault",
        Alignment::Left => "AlignLeft",
        Alignment::Right => "AlignRight",
        Alignment::Center => "AlignCenter",
    })
}

fn inline(inline: &Inline) -> Doc {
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

fn citation(citation: &Citation) -> Doc {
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
fn quoted(value: &str) -> String {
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
