//! Reader for Pandoc's `native` format.
//!
//! Pandoc 3.14 reads native input with Haskell's derived `Read` instances of
//! the pandoc-types 1.23.1.2 data types, trying in order a whole `Pandoc`
//! value, a `[Block]` list, a single `Block`, an `[Inline]` list and a single
//! `Inline`; inline results are wrapped in one `Plain` block. Any other input
//! is the error `couldn't read native`. This module converts the untyped
//! values from [`super::haskell`] into the document model with the same
//! fallbacks. See `docs/native-reader.md`.

use super::east_asian;
use super::haskell::{self, ParseError, Pos, Value};
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tab_options::normalize_source;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColumnSpec, Document, Inline,
    ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType, MetaValue, QuoteType, Row,
    Table, TableBody, TableFoot, TableHead, Target,
};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;

/// Extensions Pandoc 3.14 accepts for `native` input.
pub const EXTENSIONS: &[&str] = &["east_asian_line_breaks"];

/// Brackets, parentheses and braces allowed per level of the document
/// model's depth limit. Most model levels need one or two brackets, so this
/// admits every document the depth limit admits except tables nested more
/// than about 128 deep, while bounding the reader's recursion (and so its
/// stack use) on hostile input.
const NESTING_PER_DEPTH: usize = 2;

pub struct NativeReader;

impl Reader for NativeReader {
    fn supports_extension(&self, name: &str) -> bool {
        EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context
            .check_input_size(source.len())
            .map_err(|error| FormatError::new("native", error.to_string()))?;
        let decoded = decode(source);
        let normalized = normalize_source(
            &decoded,
            options.tab_stop.unwrap_or(4),
            options.preserve_tabs,
            "native",
            usize::try_from(context.max_input_bytes()).unwrap_or(usize::MAX),
        )
        .map_err(|error| FormatError::new("native", error))?;
        context
            .check_input_size(normalized.len())
            .map_err(|error| FormatError::new("native", error.to_string()))?;
        let mut east_asian_line_breaks = false;
        for extension in &options.extensions {
            if extension.name == "east_asian_line_breaks" {
                east_asian_line_breaks = extension.enabled;
            }
        }
        let max_nesting = context
            .validation_limits()
            .max_depth
            .saturating_mul(NESTING_PER_DEPTH);
        let mut document = read_normalized_with_limit(&normalized, max_nesting)
            .map_err(|message| FormatError::new("native", message))?;
        if east_asian_line_breaks {
            east_asian::remove_soft_breaks(&mut document);
        }
        Ok(document)
    }
}

/// Read native text with the default nesting limit.
pub fn read(input: &str) -> Result<Document, String> {
    read_with_limit(
        input,
        folio_core::model::ValidationLimits::default()
            .max_depth
            .saturating_mul(NESTING_PER_DEPTH),
    )
}

fn read_with_limit(input: &str, max_nesting: usize) -> Result<Document, String> {
    let source = normalize(input);
    read_normalized_with_limit(&source, max_nesting)
}

fn read_normalized_with_limit(source: &str, max_nesting: usize) -> Result<Document, String> {
    let describe =
        |error: ParseError| format!("couldn't read native: {}: {}", error.pos, error.message);
    let value = haskell::parse(source, max_nesting).map_err(describe)?;
    let (metadata, blocks) = top_level(&value).map_err(describe)?;
    Ok(Document {
        api_version: vec![1, 23, 1, 2],
        metadata,
        blocks,
        ..Document::empty()
    })
}

/// Decode UTF-8, falling back to Latin-1 as Pandoc does for invalid input.
fn decode(source: &[u8]) -> String {
    match std::str::from_utf8(source) {
        Ok(text) => text.to_owned(),
        Err(_) => source.iter().map(|&byte| char::from(byte)).collect(),
    }
}

/// Pandoc's preparation of every text input before a reader runs: drop a
/// byte-order mark and carriage returns, then expand tabs to a tab stop of 4.
/// This also applies inside string literals.
fn normalize(input: &str) -> String {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut out = String::with_capacity(input.len());
    let mut column = 0;
    for c in input.chars() {
        match c {
            '\r' => {}
            '\t' => {
                let width = 4 - column % 4;
                out.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\n' => {
                out.push(c);
                column = 0;
            }
            _ => {
                out.push(c);
                column += 1;
            }
        }
    }
    out
}

type Parsed<T> = Result<T, ParseError>;
type Metadata = BTreeMap<String, MetaValue>;
type TopLevel = (Metadata, Vec<Block>);

/// Try `Pandoc`, `[Block]`, `Block`, `[Inline]` and `Inline` in Pandoc's
/// order. When all fail, report the failure that got furthest.
fn top_level(value: &Value) -> Parsed<TopLevel> {
    let attempts: [fn(&Value) -> Parsed<TopLevel>; 5] = [
        pandoc,
        |value| Ok((Metadata::new(), blocks(value)?)),
        |value| Ok((Metadata::new(), vec![block(value)?])),
        |value| Ok((Metadata::new(), vec![Block::Plain(inlines(value)?)])),
        |value| Ok((Metadata::new(), vec![Block::Plain(vec![inline(value)?])])),
    ];
    let mut furthest: Option<ParseError> = None;
    for attempt in attempts {
        match attempt(value) {
            Ok(result) => return Ok(result),
            Err(error) => {
                if furthest.as_ref().is_none_or(|best| error.pos > best.pos) {
                    furthest = Some(error);
                }
            }
        }
    }
    Err(furthest.unwrap_or_else(|| ParseError::new(Pos::default(), "no value")))
}

fn expected<T>(value: &Value, what: &str) -> Parsed<T> {
    Err(ParseError::new(value.pos(), format!("expected {what}")))
}

/// A constructor application's name and arguments.
fn constructor<'v>(value: &'v Value, what: &str) -> Parsed<(&'v str, &'v [Value])> {
    match value {
        Value::App { name, args, .. } => Ok((name, args)),
        _ => expected(value, what),
    }
}

fn arguments<'v>(value: &Value, args: &'v [Value], arity: usize) -> Parsed<&'v [Value]> {
    if args.len() == arity {
        Ok(args)
    } else {
        let Value::App { name, .. } = value else {
            return expected(value, "a constructor");
        };
        Err(ParseError::new(
            value.pos(),
            format!(
                "{name} takes {arity} argument{}, found {}",
                if arity == 1 { "" } else { "s" },
                args.len()
            ),
        ))
    }
}

/// A constructor of a known name with exactly `arity` arguments.
fn named<'v>(value: &'v Value, name: &str, arity: usize) -> Parsed<&'v [Value]> {
    match value {
        Value::App {
            name: found, args, ..
        } if found == name => arguments(value, args, arity),
        _ => expected(value, name),
    }
}

fn nullary<T: Copy>(value: &Value, what: &str, choices: &[(&str, T)]) -> Parsed<T> {
    if let Value::App { name, args, .. } = value {
        if args.is_empty() {
            if let Some((_, choice)) = choices.iter().find(|(candidate, _)| candidate == name) {
                return Ok(*choice);
            }
        }
    }
    expected(value, what)
}

fn list<'v, T>(value: &'v Value, item: impl Fn(&'v Value) -> Parsed<T>) -> Parsed<Vec<T>> {
    // A plain loop keeps iterator adapters off the recursion path, which
    // matters for stack use on deeply nested input.
    let Value::List(items, _) = value else {
        return expected(value, "a list");
    };
    let mut out = Vec::with_capacity(items.len());
    for value in items {
        out.push(item(value)?);
    }
    Ok(out)
}

fn tuple(value: &Value, size: usize) -> Parsed<&[Value]> {
    match value {
        Value::Tuple(items, _) if items.len() == size => Ok(items),
        _ => expected(value, &format!("a {size}-tuple")),
    }
}

/// `Text` reads as a string literal or as a list of character literals.
fn text(value: &Value) -> Parsed<String> {
    match value {
        Value::Str(text, _) => Ok(text.clone()),
        Value::List(items, _) => items
            .iter()
            .map(|item| match item {
                Value::Char(c, _) => Ok(*c),
                _ => expected(item, "a character literal"),
            })
            .collect(),
        _ => expected(value, "a string"),
    }
}

/// `Int`: an integer literal, wrapped modulo 2^64 like `fromInteger`.
fn int(value: &Value) -> Parsed<i64> {
    match value {
        Value::Number {
            negative, lexeme, ..
        } if lexeme.fraction.is_none() && lexeme.exponent.is_none() => {
            let radix = u64::from(lexeme.radix);
            let magnitude = lexeme.integer.chars().fold(0u64, |acc, digit| {
                acc.wrapping_mul(radix)
                    .wrapping_add(u64::from(digit.to_digit(lexeme.radix).unwrap_or(0)))
            }) as i64;
            Ok(if *negative {
                magnitude.wrapping_neg()
            } else {
                magnitude
            })
        }
        _ => expected(value, "an integer"),
    }
}

/// `Double`: any numeric literal, or `NaN`. `Infinity` has no
/// representation in the model's JSON output and is rejected.
fn double(value: &Value) -> Parsed<f64> {
    match value {
        Value::Number {
            negative,
            lexeme,
            pos,
        } => {
            let magnitude = if lexeme.radix == 10 {
                let literal = format!(
                    "{}.{}e{}",
                    lexeme.integer,
                    lexeme.fraction.as_deref().unwrap_or("0"),
                    lexeme.exponent.as_deref().unwrap_or("0")
                );
                literal
                    .parse::<f64>()
                    .map_err(|_| ParseError::new(*pos, "invalid floating-point literal"))?
            } else {
                let radix = u128::from(lexeme.radix);
                let mut exact: u128 = 0;
                for digit in lexeme.integer.chars() {
                    exact = exact
                        .checked_mul(radix)
                        .and_then(|v| v.checked_add(u128::from(digit.to_digit(lexeme.radix)?)))
                        .ok_or_else(|| {
                            ParseError::new(*pos, "floating-point literal is too large")
                        })?;
                }
                exact as f64
            };
            if magnitude.is_infinite() {
                return Err(ParseError::new(
                    *pos,
                    "an infinite column width is not supported",
                ));
            }
            Ok(if *negative { -magnitude } else { magnitude })
        }
        Value::App { name, args, .. } if name == "NaN" && args.is_empty() => Ok(f64::NAN),
        Value::App { name, args, pos } if name == "Infinity" && args.is_empty() => Err(
            ParseError::new(*pos, "an infinite column width is not supported"),
        ),
        _ => expected(value, "a number"),
    }
}

fn bool(value: &Value) -> Parsed<bool> {
    nullary(value, "True or False", &[("True", true), ("False", false)])
}

fn maybe<'v, T>(value: &'v Value, item: impl Fn(&'v Value) -> Parsed<T>) -> Parsed<Option<T>> {
    let (name, args) = constructor(value, "Nothing or Just")?;
    match name {
        "Nothing" => {
            arguments(value, args, 0)?;
            Ok(None)
        }
        "Just" => Ok(Some(item(&arguments(value, args, 1)?[0])?)),
        _ => expected(value, "Nothing or Just"),
    }
}

/// A record with exactly the given fields, in declaration order.
fn record<'v>(value: &'v Value, name: &str, field_names: &[&str]) -> Parsed<Vec<&'v Value>> {
    match value {
        Value::Record {
            name: found,
            fields,
            pos,
        } if found == name => {
            if fields.len() != field_names.len()
                || fields
                    .iter()
                    .zip(field_names)
                    .any(|((field, _), expected)| field != expected)
            {
                return Err(ParseError::new(
                    *pos,
                    format!("{name} needs the fields {}", field_names.join(", ")),
                ));
            }
            Ok(fields.iter().map(|(_, value)| value).collect())
        }
        _ => expected(value, &format!("{name} {{ ... }}")),
    }
}

/// A newtype around `Int`, such as `RowSpan 1`.
fn int_newtype(value: &Value, name: &str) -> Parsed<i64> {
    int(&named(value, name, 1)?[0])
}

fn attr(value: &Value) -> Parsed<Attr> {
    let parts = tuple(value, 3)?;
    Ok(Attr {
        identifier: text(&parts[0])?,
        classes: list(&parts[1], text)?,
        key_values: list(&parts[2], |pair| {
            let pair = tuple(pair, 2)?;
            Ok((text(&pair[0])?, text(&pair[1])?))
        })?,
    })
}

fn format(value: &Value) -> Parsed<String> {
    text(&named(value, "Format", 1)?[0])
}

fn target(value: &Value) -> Parsed<Target> {
    let parts = tuple(value, 2)?;
    Ok(Target {
        url: text(&parts[0])?,
        title: text(&parts[1])?,
    })
}

fn alignment(value: &Value) -> Parsed<Alignment> {
    nullary(
        value,
        "an Alignment",
        &[
            ("AlignLeft", Alignment::Left),
            ("AlignRight", Alignment::Right),
            ("AlignCenter", Alignment::Center),
            ("AlignDefault", Alignment::Default),
        ],
    )
}

fn pandoc(value: &Value) -> Parsed<TopLevel> {
    let args = named(value, "Pandoc", 2)?;
    let meta = record(&args[0], "Meta", &["unMeta"])?;
    Ok((meta_map(meta[0])?, blocks(&args[1])?))
}

/// `Data.Map.fromList`; a later duplicate key replaces an earlier one.
fn meta_map(value: &Value) -> Parsed<Metadata> {
    let entries = list(&named(value, "fromList", 1)?[0], |entry| {
        let pair = tuple(entry, 2)?;
        Ok((text(&pair[0])?, meta_value(&pair[1])?))
    })?;
    Ok(entries.into_iter().collect())
}

fn meta_value(value: &Value) -> Parsed<MetaValue> {
    let (name, args) = constructor(value, "a MetaValue constructor")?;
    let one = || arguments(value, args, 1).map(|args| &args[0]);
    Ok(match name {
        "MetaMap" => MetaValue::Map(meta_map(one()?)?),
        "MetaList" => MetaValue::List(list(one()?, meta_value)?),
        "MetaBool" => MetaValue::Bool(bool(one()?)?),
        "MetaString" => MetaValue::String(text(one()?)?),
        "MetaInlines" => MetaValue::Inlines(inlines(one()?)?),
        "MetaBlocks" => MetaValue::Blocks(blocks(one()?)?),
        _ => return expected(value, "a MetaValue constructor"),
    })
}

fn inlines(value: &Value) -> Parsed<Vec<Inline>> {
    list(value, inline)
}

fn blocks(value: &Value) -> Parsed<Vec<Block>> {
    list(value, block)
}

/// Builds a constructor's value from its arguments, whose count the table
/// entry has already checked.
type Build<T> = fn(&[Value]) -> Parsed<T>;

/// Convert a constructor listed in `table` as `(name, arity, build)`.
///
/// Keeping each constructor in its own small function (rather than one large
/// `match`) keeps the stack frames on the recursion through nested inlines
/// and blocks small, which matters for deeply nested input in debug builds.
fn construct<T>(value: &Value, what: &str, table: &[(&str, usize, Build<T>)]) -> Parsed<T> {
    let (name, args) = constructor(value, what)?;
    let Some((_, arity, build)) = table.iter().find(|(candidate, ..)| *candidate == name) else {
        return expected(value, what);
    };
    build(arguments(value, args, *arity)?)
}

const INLINE_CONSTRUCTORS: &[(&str, usize, Build<Inline>)] = &[
    ("Str", 1, |a| Ok(Inline::Str(text(&a[0])?))),
    ("Emph", 1, |a| Ok(Inline::Emph(inlines(&a[0])?))),
    ("Underline", 1, |a| Ok(Inline::Underline(inlines(&a[0])?))),
    ("Strong", 1, |a| Ok(Inline::Strong(inlines(&a[0])?))),
    ("Strikeout", 1, |a| Ok(Inline::Strikeout(inlines(&a[0])?))),
    ("Superscript", 1, |a| {
        Ok(Inline::Superscript(inlines(&a[0])?))
    }),
    ("Subscript", 1, |a| Ok(Inline::Subscript(inlines(&a[0])?))),
    ("SmallCaps", 1, |a| Ok(Inline::SmallCaps(inlines(&a[0])?))),
    ("Quoted", 2, |a| {
        let quote = nullary(
            &a[0],
            "a QuoteType",
            &[
                ("SingleQuote", QuoteType::SingleQuote),
                ("DoubleQuote", QuoteType::DoubleQuote),
            ],
        )?;
        Ok(Inline::Quoted(quote, inlines(&a[1])?))
    }),
    ("Cite", 2, |a| {
        Ok(Inline::Cite(list(&a[0], citation)?, inlines(&a[1])?))
    }),
    ("Code", 2, |a| Ok(Inline::Code(attr(&a[0])?, text(&a[1])?))),
    ("Space", 0, |_| Ok(Inline::Space)),
    ("SoftBreak", 0, |_| Ok(Inline::SoftBreak)),
    ("LineBreak", 0, |_| Ok(Inline::LineBreak)),
    ("Math", 2, |a| {
        let math = nullary(
            &a[0],
            "a MathType",
            &[
                ("DisplayMath", MathType::DisplayMath),
                ("InlineMath", MathType::InlineMath),
            ],
        )?;
        Ok(Inline::Math(math, text(&a[1])?))
    }),
    ("RawInline", 2, |a| {
        Ok(Inline::RawInline(format(&a[0])?, text(&a[1])?))
    }),
    ("Link", 3, |a| {
        Ok(Inline::Link(attr(&a[0])?, inlines(&a[1])?, target(&a[2])?))
    }),
    ("Image", 3, |a| {
        Ok(Inline::Image(attr(&a[0])?, inlines(&a[1])?, target(&a[2])?))
    }),
    ("Note", 1, |a| Ok(Inline::Note(blocks(&a[0])?))),
    ("Span", 2, |a| {
        Ok(Inline::Span(attr(&a[0])?, inlines(&a[1])?))
    }),
];

fn inline(value: &Value) -> Parsed<Inline> {
    construct(value, "an Inline constructor", INLINE_CONSTRUCTORS)
}

fn citation(value: &Value) -> Parsed<Citation> {
    let fields = record(
        value,
        "Citation",
        &[
            "citationId",
            "citationPrefix",
            "citationSuffix",
            "citationMode",
            "citationNoteNum",
            "citationHash",
        ],
    )?;
    Ok(Citation {
        id: text(fields[0])?,
        prefix: inlines(fields[1])?,
        suffix: inlines(fields[2])?,
        mode: nullary(
            fields[3],
            "a CitationMode",
            &[
                ("AuthorInText", CitationMode::AuthorInText),
                ("SuppressAuthor", CitationMode::SuppressAuthor),
                ("NormalCitation", CitationMode::NormalCitation),
            ],
        )?,
        note_number: int(fields[4])?,
        hash: int(fields[5])?,
    })
}

const BLOCK_CONSTRUCTORS: &[(&str, usize, Build<Block>)] = &[
    ("Plain", 1, |a| Ok(Block::Plain(inlines(&a[0])?))),
    ("Para", 1, |a| Ok(Block::Para(inlines(&a[0])?))),
    ("LineBlock", 1, |a| {
        Ok(Block::LineBlock(list(&a[0], inlines)?))
    }),
    ("CodeBlock", 2, |a| {
        Ok(Block::CodeBlock(attr(&a[0])?, text(&a[1])?))
    }),
    ("RawBlock", 2, |a| {
        Ok(Block::RawBlock(format(&a[0])?, text(&a[1])?))
    }),
    ("BlockQuote", 1, |a| Ok(Block::BlockQuote(blocks(&a[0])?))),
    ("OrderedList", 2, |a| {
        Ok(Block::OrderedList(
            list_attributes(&a[0])?,
            list(&a[1], blocks)?,
        ))
    }),
    ("BulletList", 1, |a| {
        Ok(Block::BulletList(list(&a[0], blocks)?))
    }),
    ("DefinitionList", 1, |a| {
        Ok(Block::DefinitionList(list(&a[0], definition_item)?))
    }),
    ("Header", 3, |a| {
        Ok(Block::Header(int(&a[0])?, attr(&a[1])?, inlines(&a[2])?))
    }),
    ("HorizontalRule", 0, |_| Ok(Block::HorizontalRule)),
    ("Table", 6, |a| {
        Ok(Block::Table(Box::new(Table {
            attr: attr(&a[0])?,
            caption: caption(&a[1])?,
            columns: list(&a[2], column_spec)?,
            head: table_head(&a[3])?,
            bodies: list(&a[4], table_body)?,
            foot: table_foot(&a[5])?,
        })))
    }),
    ("Figure", 3, |a| {
        Ok(Block::Figure(attr(&a[0])?, caption(&a[1])?, blocks(&a[2])?))
    }),
    ("Div", 2, |a| Ok(Block::Div(attr(&a[0])?, blocks(&a[1])?))),
];

fn block(value: &Value) -> Parsed<Block> {
    construct(value, "a Block constructor", BLOCK_CONSTRUCTORS)
}

fn definition_item(value: &Value) -> Parsed<(Vec<Inline>, Vec<Vec<Block>>)> {
    let pair = tuple(value, 2)?;
    Ok((inlines(&pair[0])?, list(&pair[1], blocks)?))
}

fn list_attributes(value: &Value) -> Parsed<ListAttributes> {
    let parts = tuple(value, 3)?;
    Ok(ListAttributes {
        start: int(&parts[0])?,
        style: nullary(
            &parts[1],
            "a ListNumberStyle",
            &[
                ("DefaultStyle", ListNumberStyle::DefaultStyle),
                ("Example", ListNumberStyle::Example),
                ("Decimal", ListNumberStyle::Decimal),
                ("LowerRoman", ListNumberStyle::LowerRoman),
                ("UpperRoman", ListNumberStyle::UpperRoman),
                ("LowerAlpha", ListNumberStyle::LowerAlpha),
                ("UpperAlpha", ListNumberStyle::UpperAlpha),
            ],
        )?,
        delimiter: nullary(
            &parts[2],
            "a ListNumberDelim",
            &[
                ("DefaultDelim", ListNumberDelimiter::DefaultDelim),
                ("Period", ListNumberDelimiter::Period),
                ("OneParen", ListNumberDelimiter::OneParen),
                ("TwoParens", ListNumberDelimiter::TwoParens),
            ],
        )?,
    })
}

fn caption(value: &Value) -> Parsed<Caption> {
    let args = named(value, "Caption", 2)?;
    Ok(Caption {
        short: maybe(&args[0], inlines)?,
        long: blocks(&args[1])?,
    })
}

fn column_spec(value: &Value) -> Parsed<ColumnSpec> {
    let parts = tuple(value, 2)?;
    let (name, args) = constructor(&parts[1], "ColWidth or ColWidthDefault")?;
    let width = match name {
        "ColWidthDefault" => {
            arguments(&parts[1], args, 0)?;
            None
        }
        "ColWidth" => Some(double(&arguments(&parts[1], args, 1)?[0])?),
        _ => return expected(&parts[1], "ColWidth or ColWidthDefault"),
    };
    Ok(ColumnSpec {
        alignment: alignment(&parts[0])?,
        width,
    })
}

fn table_head(value: &Value) -> Parsed<TableHead> {
    let args = named(value, "TableHead", 2)?;
    Ok(TableHead {
        attr: attr(&args[0])?,
        rows: list(&args[1], row)?,
    })
}

fn table_body(value: &Value) -> Parsed<TableBody> {
    let args = named(value, "TableBody", 4)?;
    Ok(TableBody {
        attr: attr(&args[0])?,
        row_head_columns: int_newtype(&args[1], "RowHeadColumns")?,
        intermediate_head: list(&args[2], row)?,
        body_rows: list(&args[3], row)?,
    })
}

fn table_foot(value: &Value) -> Parsed<TableFoot> {
    let args = named(value, "TableFoot", 2)?;
    Ok(TableFoot {
        attr: attr(&args[0])?,
        rows: list(&args[1], row)?,
    })
}

fn row(value: &Value) -> Parsed<Row> {
    let args = named(value, "Row", 2)?;
    Ok(Row {
        attr: attr(&args[0])?,
        cells: list(&args[1], cell)?,
    })
}

fn cell(value: &Value) -> Parsed<Cell> {
    let args = named(value, "Cell", 5)?;
    Ok(Cell {
        attr: attr(&args[0])?,
        alignment: alignment(&args[1])?,
        row_span: int_newtype(&args[2], "RowSpan")?,
        column_span: int_newtype(&args[3], "ColSpan")?,
        blocks: blocks(&args[4])?,
    })
}
