//! Versioned Pandoc 1.23.1.2 JSON interchange codec. Every constructor in the
//! core document model is encoded/decoded; malformed and unknown input fails
//! explicitly with a JSON-pointer location and is never silently discarded.
use folio_core::model::*;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, BufWriter, Write};

mod stream;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonCodecError {
    pub pointer: String,
    pub message: String,
}
impl fmt::Display for JsonCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {}",
            if self.pointer.is_empty() {
                "/"
            } else {
                &self.pointer
            },
            self.message
        )
    }
}
impl std::error::Error for JsonCodecError {}
type Result<T> = std::result::Result<T, JsonCodecError>;
fn error(pointer: &str, message: impl Into<String>) -> JsonCodecError {
    JsonCodecError {
        pointer: pointer.into(),
        message: message.into(),
    }
}
fn items<T>(v: &Value, p: &str, mut f: impl FnMut(&Value, &str) -> Result<T>) -> Result<Vec<T>> {
    v.as_array()
        .ok_or_else(|| error(p, "expected array"))?
        .iter()
        .enumerate()
        .map(|(i, x)| f(x, &format!("{p}/{i}")))
        .collect()
}
fn tagged<'a>(v: &'a Value, p: &str) -> Result<(&'a str, Option<&'a Value>)> {
    let o = v
        .as_object()
        .ok_or_else(|| error(p, "expected constructor object"))?;
    Ok((
        o.get("t")
            .and_then(Value::as_str)
            .ok_or_else(|| error(p, "missing string constructor tag 't'"))?,
        o.get("c"),
    ))
}
fn payload<'a>(v: Option<&'a Value>, p: &str) -> Result<&'a Value> {
    v.ok_or_else(|| error(p, "missing constructor payload"))
}
fn escape_pointer_token(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}
fn nullary(c: Option<&Value>, p: &str) -> Result<()> {
    if c.is_some() {
        Err(error(p, "nullary constructor must not have a 'c' payload"))
    } else {
        Ok(())
    }
}
fn args<'a>(v: &'a Value, n: usize, p: &str) -> Result<&'a [Value]> {
    let a = v
        .as_array()
        .ok_or_else(|| error(p, "expected constructor payload array"))?;
    if a.len() != n {
        return Err(error(
            p,
            format!("expected {n} constructor fields, got {}", a.len()),
        ));
    }
    Ok(a)
}
fn text<'a>(v: &'a Value, p: &str) -> Result<&'a str> {
    v.as_str().ok_or_else(|| error(p, "expected string"))
}
fn int(v: &Value, p: &str) -> Result<i64> {
    v.as_i64()
        .ok_or_else(|| error(p, "expected signed integer"))
}
fn attr(v: &Value, p: &str) -> Result<Attr> {
    let a = args(v, 3, p)?;
    Ok(Attr {
        identifier: text(&a[0], &format!("{p}/0"))?.into(),
        classes: items(&a[1], &format!("{p}/1"), |x, q| Ok(text(x, q)?.into()))?,
        key_values: items(&a[2], &format!("{p}/2"), |x, q| {
            let pair = args(x, 2, q)?;
            Ok((text(&pair[0], q)?.into(), text(&pair[1], q)?.into()))
        })?,
    })
}
fn enum_value<T: Copy>(v: &Value, p: &str, values: &[(&str, T)]) -> Result<T> {
    let (name, _) = tagged(v, p)?;
    values
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, v)| *v)
        .ok_or_else(|| error(p, format!("unknown constructor {name:?}")))
}
fn alignment(v: &Value, p: &str) -> Result<Alignment> {
    enum_value(
        v,
        p,
        &[
            ("AlignDefault", Alignment::Default),
            ("AlignLeft", Alignment::Left),
            ("AlignRight", Alignment::Right),
            ("AlignCenter", Alignment::Center),
        ],
    )
}
fn inline(v: &Value, p: &str) -> Result<Inline> {
    let (t, c) = tagged(v, p)?;
    let cp = format!("{p}/c");
    let list = |x: &Value, q: &str| items(x, q, inline);
    Ok(match t {
        "Str" => Inline::Str(text(payload(c, &cp)?, &cp)?.into()),
        "Space" => {
            nullary(c, p)?;
            Inline::Space
        }
        "SoftBreak" => {
            nullary(c, p)?;
            Inline::SoftBreak
        }
        "LineBreak" => {
            nullary(c, p)?;
            Inline::LineBreak
        }
        "Emph" => Inline::Emph(list(payload(c, &cp)?, &cp)?),
        "Underline" => Inline::Underline(list(payload(c, &cp)?, &cp)?),
        "Strong" => Inline::Strong(list(payload(c, &cp)?, &cp)?),
        "Strikeout" => Inline::Strikeout(list(payload(c, &cp)?, &cp)?),
        "Superscript" => Inline::Superscript(list(payload(c, &cp)?, &cp)?),
        "Subscript" => Inline::Subscript(list(payload(c, &cp)?, &cp)?),
        "SmallCaps" => Inline::SmallCaps(list(payload(c, &cp)?, &cp)?),
        "Quoted" => {
            let a = args(payload(c, &cp)?, 2, &cp)?;
            Inline::Quoted(
                enum_value(
                    &a[0],
                    &format!("{cp}/0"),
                    &[
                        ("SingleQuote", QuoteType::SingleQuote),
                        ("DoubleQuote", QuoteType::DoubleQuote),
                    ],
                )?,
                list(&a[1], &format!("{cp}/1"))?,
            )
        }
        "Code" => {
            let a = args(payload(c, &cp)?, 2, &cp)?;
            Inline::Code(
                attr(&a[0], &format!("{cp}/0"))?,
                text(&a[1], &format!("{cp}/1"))?.into(),
            )
        }
        "Math" => {
            let a = args(payload(c, &cp)?, 2, &cp)?;
            Inline::Math(
                enum_value(
                    &a[0],
                    &format!("{cp}/0"),
                    &[
                        ("DisplayMath", MathType::DisplayMath),
                        ("InlineMath", MathType::InlineMath),
                    ],
                )?,
                text(&a[1], &format!("{cp}/1"))?.into(),
            )
        }
        "RawInline" => {
            let a = args(payload(c, &cp)?, 2, &cp)?;
            Inline::RawInline(
                text(&a[0], &format!("{cp}/0"))?.into(),
                text(&a[1], &format!("{cp}/1"))?.into(),
            )
        }
        "Link" | "Image" => {
            let a = args(payload(c, &cp)?, 3, &cp)?;
            let target = args(&a[2], 2, &format!("{cp}/2"))?;
            let at = attr(&a[0], &format!("{cp}/0"))?;
            let label = list(&a[1], &format!("{cp}/1"))?;
            let dst = Target {
                url: text(&target[0], &format!("{cp}/2/0"))?.into(),
                title: text(&target[1], &format!("{cp}/2/1"))?.into(),
            };
            if t == "Link" {
                Inline::Link(at, label, dst)
            } else {
                Inline::Image(at, label, dst)
            }
        }
        "Span" => {
            let a = args(payload(c, &cp)?, 2, &cp)?;
            Inline::Span(
                attr(&a[0], &format!("{cp}/0"))?,
                list(&a[1], &format!("{cp}/1"))?,
            )
        }
        "Note" => Inline::Note(items(payload(c, &cp)?, &cp, block)?),
        "Cite" => {
            let a = args(payload(c, &cp)?, 2, &cp)?;
            Inline::Cite(
                items(&a[0], &format!("{cp}/0"), citation)?,
                list(&a[1], &format!("{cp}/1"))?,
            )
        }
        _ => return Err(error(p, format!("unknown Inline constructor {t:?}"))),
    })
}
fn citation(v: &Value, p: &str) -> Result<Citation> {
    let o = v
        .as_object()
        .ok_or_else(|| error(p, "expected Citation object"))?;
    let get = |k: &str| {
        o.get(k)
            .ok_or_else(|| error(&format!("{p}/{k}"), "missing field"))
    };
    Ok(Citation {
        id: text(get("citationId")?, &format!("{p}/citationId"))?.into(),
        mode: enum_value(
            get("citationMode")?,
            &format!("{p}/citationMode"),
            &[
                ("AuthorInText", CitationMode::AuthorInText),
                ("SuppressAuthor", CitationMode::SuppressAuthor),
                ("NormalCitation", CitationMode::NormalCitation),
            ],
        )?,
        prefix: items(
            get("citationPrefix")?,
            &format!("{p}/citationPrefix"),
            inline,
        )?,
        suffix: items(
            get("citationSuffix")?,
            &format!("{p}/citationSuffix"),
            inline,
        )?,
        note_number: int(get("citationNoteNum")?, &format!("{p}/citationNoteNum"))?,
        hash: int(get("citationHash")?, &format!("{p}/citationHash"))?,
    })
}
fn list_attributes(v: &Value, p: &str) -> Result<ListAttributes> {
    let z = args(v, 3, p)?;
    Ok(ListAttributes {
        start: int(&z[0], &format!("{p}/0"))?,
        style: enum_value(
            &z[1],
            &format!("{p}/1"),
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
        delimiter: enum_value(
            &z[2],
            &format!("{p}/2"),
            &[
                ("DefaultDelim", ListNumberDelimiter::DefaultDelim),
                ("Period", ListNumberDelimiter::Period),
                ("OneParen", ListNumberDelimiter::OneParen),
                ("TwoParens", ListNumberDelimiter::TwoParens),
            ],
        )?,
    })
}
fn block(v: &Value, p: &str) -> Result<Block> {
    let (t, c) = tagged(v, p)?;
    let cp = format!("{p}/c");
    let need = || payload(c, &cp);
    let inls = |x: &Value, q: &str| items(x, q, inline);
    let blocks = |x: &Value, q: &str| items(x, q, block);
    Ok(match t {
        "Plain" => Block::Plain(inls(need()?, &cp)?),
        "Para" => Block::Para(inls(need()?, &cp)?),
        "LineBlock" => Block::LineBlock(items(need()?, &cp, |x, q| inls(x, q))?),
        "CodeBlock" => {
            let a = args(need()?, 2, &cp)?;
            Block::CodeBlock(
                attr(&a[0], &format!("{cp}/0"))?,
                text(&a[1], &format!("{cp}/1"))?.into(),
            )
        }
        "RawBlock" => {
            let a = args(need()?, 2, &cp)?;
            Block::RawBlock(
                text(&a[0], &format!("{cp}/0"))?.into(),
                text(&a[1], &format!("{cp}/1"))?.into(),
            )
        }
        "BlockQuote" => Block::BlockQuote(blocks(need()?, &cp)?),
        "BulletList" => Block::BulletList(items(need()?, &cp, |x, q| blocks(x, q))?),
        "OrderedList" => {
            let a = args(need()?, 2, &cp)?;
            Block::OrderedList(
                list_attributes(&a[0], &format!("{cp}/0"))?,
                items(&a[1], &format!("{cp}/1"), |x, q| blocks(x, q))?,
            )
        }
        "DefinitionList" => Block::DefinitionList(items(need()?, &cp, |x, q| {
            let a = args(x, 2, q)?;
            Ok((
                inls(&a[0], &format!("{q}/0"))?,
                items(&a[1], &format!("{q}/1"), |y, z| blocks(y, z))?,
            ))
        })?),
        "Header" => {
            let a = args(need()?, 3, &cp)?;
            Block::Header(
                int(&a[0], &format!("{cp}/0"))?,
                attr(&a[1], &format!("{cp}/1"))?,
                inls(&a[2], &format!("{cp}/2"))?,
            )
        }
        "HorizontalRule" => {
            nullary(c, p)?;
            Block::HorizontalRule
        }
        "Div" => {
            let a = args(need()?, 2, &cp)?;
            Block::Div(
                attr(&a[0], &format!("{cp}/0"))?,
                blocks(&a[1], &format!("{cp}/1"))?,
            )
        }
        "Figure" => {
            let a = args(need()?, 3, &cp)?;
            Block::Figure(
                attr(&a[0], &format!("{cp}/0"))?,
                caption(&a[1], &format!("{cp}/1"))?,
                blocks(&a[2], &format!("{cp}/2"))?,
            )
        }
        "Table" => Block::Table(Box::new(table(need()?, &cp)?)),
        _ => return Err(error(p, format!("unknown Block constructor {t:?}"))),
    })
}
fn caption(v: &Value, p: &str) -> Result<Caption> {
    let a = args(v, 2, p)?;
    Ok(Caption {
        short: if a[0].is_null() {
            None
        } else {
            Some(items(&a[0], &format!("{p}/0"), inline)?)
        },
        long: items(&a[1], &format!("{p}/1"), block)?,
    })
}
fn table(v: &Value, p: &str) -> Result<Table> {
    let a = args(v, 6, p)?;
    let columns = items(&a[2], &format!("{p}/2"), |x, q| {
        let z = args(x, 2, q)?;
        let width = match tagged(&z[1], &format!("{q}/1"))? {
            ("ColWidthDefault", _) => None,
            ("ColWidth", Some(value)) => Some(
                value
                    .as_f64()
                    .ok_or_else(|| error(&format!("{q}/1/c"), "expected number"))?,
            ),
            (name, _) => {
                return Err(error(
                    &format!("{q}/1"),
                    format!("unknown column width constructor {name:?}"),
                ));
            }
        };
        Ok(ColumnSpec {
            alignment: alignment(&z[0], &format!("{q}/0"))?,
            width,
        })
    })?;
    let h = args(&a[3], 2, &format!("{p}/3"))?;
    let bodies = items(&a[4], &format!("{p}/4"), |x, q| {
        let z = args(x, 4, q)?;
        Ok(TableBody {
            attr: attr(&z[0], &format!("{q}/0"))?,
            row_head_columns: int(&z[1], &format!("{q}/1"))?,
            intermediate_head: items(&z[2], &format!("{q}/2"), row)?,
            body_rows: items(&z[3], &format!("{q}/3"), row)?,
        })
    })?;
    let f = args(&a[5], 2, &format!("{p}/5"))?;
    Ok(Table {
        attr: attr(&a[0], &format!("{p}/0"))?,
        caption: caption(&a[1], &format!("{p}/1"))?,
        columns,
        head: TableHead {
            attr: attr(&h[0], &format!("{p}/3/0"))?,
            rows: items(&h[1], &format!("{p}/3/1"), row)?,
        },
        bodies,
        foot: TableFoot {
            attr: attr(&f[0], &format!("{p}/5/0"))?,
            rows: items(&f[1], &format!("{p}/5/1"), row)?,
        },
    })
}
fn row(v: &Value, p: &str) -> Result<Row> {
    let a = args(v, 2, p)?;
    Ok(Row {
        attr: attr(&a[0], &format!("{p}/0"))?,
        cells: items(&a[1], &format!("{p}/1"), cell)?,
    })
}
fn cell(v: &Value, p: &str) -> Result<Cell> {
    let a = args(v, 5, p)?;
    Ok(Cell {
        attr: attr(&a[0], &format!("{p}/0"))?,
        alignment: alignment(&a[1], &format!("{p}/1"))?,
        row_span: int(&a[2], &format!("{p}/2"))?,
        column_span: int(&a[3], &format!("{p}/3"))?,
        blocks: items(&a[4], &format!("{p}/4"), block)?,
    })
}
fn meta(v: &Value, p: &str) -> Result<MetaValue> {
    let (t, c) = tagged(v, p)?;
    Ok(match t {
        "MetaString" => MetaValue::String(
            payload(c, p)?
                .as_str()
                .ok_or_else(|| error(p, "MetaString expects string"))?
                .into(),
        ),
        "MetaBool" => MetaValue::Bool(
            payload(c, p)?
                .as_bool()
                .ok_or_else(|| error(p, "MetaBool expects boolean"))?,
        ),
        "MetaInlines" => MetaValue::Inlines(items(payload(c, p)?, p, inline)?),
        "MetaBlocks" => MetaValue::Blocks(items(payload(c, p)?, p, block)?),
        "MetaList" => MetaValue::List(items(payload(c, p)?, p, meta)?),
        "MetaMap" => {
            let m = payload(c, p)?
                .as_object()
                .ok_or_else(|| error(p, "MetaMap expects object"))?;
            MetaValue::Map(
                m.iter()
                    .map(|(k, v)| {
                        meta(v, &format!("{p}/{}", escape_pointer_token(k))).map(|v| (k.clone(), v))
                    })
                    .collect::<Result<BTreeMap<_, _>>>()?,
            )
        }
        _ => return Err(error(p, format!("unsupported MetaValue constructor {t:?}"))),
    })
}
fn validate_api_version(ver: &[u64]) -> Result<()> {
    if ver.len() < 2 || ver[0] != 1 || ver[1] != 23 {
        return Err(error(
            "/pandoc-api-version",
            format!("unsupported API version {ver:?}; expected 1.23.x"),
        ));
    }
    Ok(())
}
pub fn decode(bytes: &[u8]) -> Result<Document> {
    if let Some((members, blocks)) = stream::document(bytes)
        && let Ok(document) = decode_members(&members, |_| Ok(blocks))
    {
        return Ok(document);
    }
    let v: Value =
        serde_json::from_slice(bytes).map_err(|e| error("", format!("invalid JSON: {e}")))?;
    let o = v
        .as_object()
        .ok_or_else(|| error("", "document must be an object"))?;
    decode_members(o, |o| {
        items(
            o.get("blocks")
                .ok_or_else(|| error("/blocks", "missing field"))?,
            "/blocks",
            block,
        )
    })
}
fn decode_members(
    o: &Map<String, Value>,
    blocks: impl FnOnce(&Map<String, Value>) -> Result<Vec<Block>>,
) -> Result<Document> {
    let ver = items(
        o.get("pandoc-api-version")
            .ok_or_else(|| error("/pandoc-api-version", "missing field"))?,
        "/pandoc-api-version",
        |v, p| {
            v.as_u64()
                .ok_or_else(|| error(p, "version component must be unsigned integer"))
        },
    )?;
    validate_api_version(&ver)?;
    let blocks = blocks(o)?;
    let m = o
        .get("meta")
        .ok_or_else(|| error("/meta", "missing field"))?
        .as_object()
        .ok_or_else(|| error("/meta", "expected object"))?;
    let metadata = m
        .iter()
        .map(|(k, v)| {
            meta(v, &format!("/meta/{}", escape_pointer_token(k))).map(|x| (k.clone(), x))
        })
        .collect::<Result<_>>()?;
    Ok(Document {
        api_version: ver,
        metadata,
        blocks,
        ..Document::empty()
    })
}
pub fn encode(doc: &Document) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    encode_to_writer(doc, &mut bytes)?;
    Ok(bytes)
}

/// Write a document as JSON, byte for byte as Pandoc does.
pub fn encode_to_writer(doc: &Document, writer: &mut impl Write) -> Result<()> {
    validate_api_version(&doc.api_version)?;
    let mut encoder = Encoder {
        output: BufWriter::with_capacity(4096, writer),
    };
    encoder
        .document(doc)
        .and_then(|()| encoder.output.flush())
        .map_err(|e| error("", e.to_string()))
}

/// Version of pandoc-types that output declares, whatever the input said.
const API_VERSION: [u64; 4] = [1, 23, 1, 2];

struct Encoder<W: Write> {
    output: W,
}

impl<W: Write> Encoder<W> {
    fn raw(&mut self, text: &str) -> io::Result<()> {
        self.output.write_all(text.as_bytes())
    }

    fn string(&mut self, text: &str) -> io::Result<()> {
        self.raw("\"")?;
        let mut start = 0;
        for (index, character) in text.char_indices() {
            let escaped = match character {
                '"' => "\\\"".to_owned(),
                '\\' => "\\\\".to_owned(),
                '\n' => "\\n".to_owned(),
                '\r' => "\\r".to_owned(),
                '\t' => "\\t".to_owned(),
                '\0'..='\u{1f}' => format!("\\u{:04x}", u32::from(character)),
                _ => continue,
            };
            self.raw(&text[start..index])?;
            self.raw(&escaped)?;
            start = index + 1;
        }
        self.raw(&text[start..])?;
        self.raw("\"")
    }

    fn array<T>(
        &mut self,
        items: &[T],
        mut item: impl FnMut(&mut Self, &T) -> io::Result<()>,
    ) -> io::Result<()> {
        self.raw("[")?;
        for (index, value) in items.iter().enumerate() {
            if index > 0 {
                self.raw(",")?;
            }
            item(self, value)?;
        }
        self.raw("]")
    }

    fn constant(&mut self, name: &str) -> io::Result<()> {
        self.raw("{\"t\":\"")?;
        self.raw(name)?;
        self.raw("\"}")
    }

    fn tagged(
        &mut self,
        name: &str,
        content: impl FnOnce(&mut Self) -> io::Result<()>,
    ) -> io::Result<()> {
        self.raw("{\"t\":\"")?;
        self.raw(name)?;
        self.raw("\",\"c\":")?;
        content(self)?;
        self.raw("}")
    }

    fn document(&mut self, doc: &Document) -> io::Result<()> {
        self.raw("{\"pandoc-api-version\":")?;
        self.array(&API_VERSION, |out, part| out.raw(&part.to_string()))?;
        self.raw(",\"meta\":")?;
        self.meta_map(&doc.metadata)?;
        self.raw(",\"blocks\":")?;
        self.blocks(&doc.blocks)?;
        self.raw("}")
    }

    fn meta_map(&mut self, map: &BTreeMap<String, MetaValue>) -> io::Result<()> {
        self.raw("{")?;
        for (index, (key, value)) in map.iter().enumerate() {
            if index > 0 {
                self.raw(",")?;
            }
            self.string(key)?;
            self.raw(":")?;
            self.meta(value)?;
        }
        self.raw("}")
    }

    fn meta(&mut self, value: &MetaValue) -> io::Result<()> {
        match value {
            MetaValue::Map(map) => self.tagged("MetaMap", |out| out.meta_map(map)),
            MetaValue::List(values) => self.tagged("MetaList", |out| {
                out.array(values, |out, value| out.meta(value))
            }),
            MetaValue::Bool(value) => self.tagged("MetaBool", |out| out.raw(&value.to_string())),
            MetaValue::String(value) => self.tagged("MetaString", |out| out.string(value)),
            MetaValue::Inlines(value) => self.tagged("MetaInlines", |out| out.inlines(value)),
            MetaValue::Blocks(value) => self.tagged("MetaBlocks", |out| out.blocks(value)),
        }
    }

    fn attr(&mut self, attr: &Attr) -> io::Result<()> {
        self.raw("[")?;
        self.string(&attr.identifier)?;
        self.raw(",")?;
        self.array(&attr.classes, |out, class| out.string(class))?;
        self.raw(",")?;
        self.array(&attr.key_values, |out, (key, value)| {
            out.raw("[")?;
            out.string(key)?;
            out.raw(",")?;
            out.string(value)?;
            out.raw("]")
        })?;
        self.raw("]")
    }

    /// `[attr,"text"]`
    fn verbatim(&mut self, attr: &Attr, text: &str) -> io::Result<()> {
        self.raw("[")?;
        self.attr(attr)?;
        self.raw(",")?;
        self.string(text)?;
        self.raw("]")
    }

    /// `["format","text"]`
    fn raw_markup(&mut self, format: &str, text: &str) -> io::Result<()> {
        self.raw("[")?;
        self.string(format)?;
        self.raw(",")?;
        self.string(text)?;
        self.raw("]")
    }

    fn inlines(&mut self, inlines: &[Inline]) -> io::Result<()> {
        self.array(inlines, |out, inline| out.inline(inline))
    }

    fn blocks(&mut self, blocks: &[Block]) -> io::Result<()> {
        self.array(blocks, |out, block| out.block(block))
    }

    fn items(&mut self, items: &[Vec<Block>]) -> io::Result<()> {
        self.array(items, |out, item| out.blocks(item))
    }

    fn inline(&mut self, inline: &Inline) -> io::Result<()> {
        match inline {
            Inline::Str(text) => self.tagged("Str", |out| out.string(text)),
            Inline::Emph(children) => self.tagged("Emph", |out| out.inlines(children)),
            Inline::Underline(children) => self.tagged("Underline", |out| out.inlines(children)),
            Inline::Strong(children) => self.tagged("Strong", |out| out.inlines(children)),
            Inline::Strikeout(children) => self.tagged("Strikeout", |out| out.inlines(children)),
            Inline::Superscript(children) => {
                self.tagged("Superscript", |out| out.inlines(children))
            }
            Inline::Subscript(children) => self.tagged("Subscript", |out| out.inlines(children)),
            Inline::SmallCaps(children) => self.tagged("SmallCaps", |out| out.inlines(children)),
            Inline::Quoted(kind, children) => self.tagged("Quoted", |out| {
                out.raw("[")?;
                out.constant(match kind {
                    QuoteType::SingleQuote => "SingleQuote",
                    QuoteType::DoubleQuote => "DoubleQuote",
                })?;
                out.raw(",")?;
                out.inlines(children)?;
                out.raw("]")
            }),
            Inline::Cite(citations, children) => self.tagged("Cite", |out| {
                out.raw("[")?;
                out.array(citations, |out, citation| out.citation(citation))?;
                out.raw(",")?;
                out.inlines(children)?;
                out.raw("]")
            }),
            Inline::Code(attr, text) => self.tagged("Code", |out| out.verbatim(attr, text)),
            Inline::Space => self.constant("Space"),
            Inline::SoftBreak => self.constant("SoftBreak"),
            Inline::LineBreak => self.constant("LineBreak"),
            Inline::Math(kind, source) => self.tagged("Math", |out| {
                out.raw("[")?;
                out.constant(match kind {
                    MathType::DisplayMath => "DisplayMath",
                    MathType::InlineMath => "InlineMath",
                })?;
                out.raw(",")?;
                out.string(source)?;
                out.raw("]")
            }),
            Inline::RawInline(format, text) => {
                self.tagged("RawInline", |out| out.raw_markup(format, text))
            }
            Inline::Link(attr, children, target) => {
                self.tagged("Link", |out| out.reference(attr, children, target))
            }
            Inline::Image(attr, children, target) => {
                self.tagged("Image", |out| out.reference(attr, children, target))
            }
            Inline::Note(blocks) => self.tagged("Note", |out| out.blocks(blocks)),
            Inline::Span(attr, children) => self.tagged("Span", |out| {
                out.raw("[")?;
                out.attr(attr)?;
                out.raw(",")?;
                out.inlines(children)?;
                out.raw("]")
            }),
        }
    }

    fn reference(&mut self, attr: &Attr, children: &[Inline], target: &Target) -> io::Result<()> {
        self.raw("[")?;
        self.attr(attr)?;
        self.raw(",")?;
        self.inlines(children)?;
        self.raw(",[")?;
        self.string(&target.url)?;
        self.raw(",")?;
        self.string(&target.title)?;
        self.raw("]]")
    }

    fn citation(&mut self, citation: &Citation) -> io::Result<()> {
        self.raw("{\"citationId\":")?;
        self.string(&citation.id)?;
        self.raw(",\"citationPrefix\":")?;
        self.inlines(&citation.prefix)?;
        self.raw(",\"citationSuffix\":")?;
        self.inlines(&citation.suffix)?;
        self.raw(",\"citationMode\":")?;
        self.constant(match citation.mode {
            CitationMode::AuthorInText => "AuthorInText",
            CitationMode::SuppressAuthor => "SuppressAuthor",
            CitationMode::NormalCitation => "NormalCitation",
        })?;
        self.raw(&format!(
            ",\"citationNoteNum\":{},\"citationHash\":{}}}",
            citation.note_number, citation.hash
        ))
    }

    fn block(&mut self, block: &Block) -> io::Result<()> {
        match block {
            Block::Plain(inlines) => self.tagged("Plain", |out| out.inlines(inlines)),
            Block::Para(inlines) => self.tagged("Para", |out| out.inlines(inlines)),
            Block::LineBlock(lines) => self.tagged("LineBlock", |out| {
                out.array(lines, |out, line| out.inlines(line))
            }),
            Block::CodeBlock(attr, text) => {
                self.tagged("CodeBlock", |out| out.verbatim(attr, text))
            }
            Block::RawBlock(format, text) => {
                self.tagged("RawBlock", |out| out.raw_markup(format, text))
            }
            Block::BlockQuote(blocks) => self.tagged("BlockQuote", |out| out.blocks(blocks)),
            Block::OrderedList(attributes, items) => self.tagged("OrderedList", |out| {
                out.raw(&format!("[[{},", attributes.start))?;
                out.constant(match attributes.style {
                    ListNumberStyle::DefaultStyle => "DefaultStyle",
                    ListNumberStyle::Example => "Example",
                    ListNumberStyle::Decimal => "Decimal",
                    ListNumberStyle::LowerRoman => "LowerRoman",
                    ListNumberStyle::UpperRoman => "UpperRoman",
                    ListNumberStyle::LowerAlpha => "LowerAlpha",
                    ListNumberStyle::UpperAlpha => "UpperAlpha",
                })?;
                out.raw(",")?;
                out.constant(match attributes.delimiter {
                    ListNumberDelimiter::DefaultDelim => "DefaultDelim",
                    ListNumberDelimiter::Period => "Period",
                    ListNumberDelimiter::OneParen => "OneParen",
                    ListNumberDelimiter::TwoParens => "TwoParens",
                })?;
                out.raw("],")?;
                out.items(items)?;
                out.raw("]")
            }),
            Block::BulletList(items) => self.tagged("BulletList", |out| out.items(items)),
            Block::DefinitionList(items) => self.tagged("DefinitionList", |out| {
                out.array(items, |out, (term, definitions)| {
                    out.raw("[")?;
                    out.inlines(term)?;
                    out.raw(",")?;
                    out.items(definitions)?;
                    out.raw("]")
                })
            }),
            Block::Header(level, attr, title) => self.tagged("Header", |out| {
                out.raw(&format!("[{level},"))?;
                out.attr(attr)?;
                out.raw(",")?;
                out.inlines(title)?;
                out.raw("]")
            }),
            Block::HorizontalRule => self.constant("HorizontalRule"),
            Block::Table(table) => self.tagged("Table", |out| out.table(table)),
            Block::Figure(attr, caption, blocks) => self.tagged("Figure", |out| {
                out.raw("[")?;
                out.attr(attr)?;
                out.raw(",")?;
                out.caption(caption)?;
                out.raw(",")?;
                out.blocks(blocks)?;
                out.raw("]")
            }),
            Block::Div(attr, blocks) => self.tagged("Div", |out| {
                out.raw("[")?;
                out.attr(attr)?;
                out.raw(",")?;
                out.blocks(blocks)?;
                out.raw("]")
            }),
        }
    }

    fn caption(&mut self, caption: &Caption) -> io::Result<()> {
        self.raw("[")?;
        match &caption.short {
            Some(short) => self.inlines(short)?,
            None => self.raw("null")?,
        }
        self.raw(",")?;
        self.blocks(&caption.long)?;
        self.raw("]")
    }

    fn alignment(&mut self, alignment: Alignment) -> io::Result<()> {
        self.constant(match alignment {
            Alignment::Default => "AlignDefault",
            Alignment::Left => "AlignLeft",
            Alignment::Right => "AlignRight",
            Alignment::Center => "AlignCenter",
        })
    }

    fn rows(&mut self, rows: &[Row]) -> io::Result<()> {
        self.array(rows, |out, row| {
            out.raw("[")?;
            out.attr(&row.attr)?;
            out.raw(",")?;
            out.array(&row.cells, |out, cell| {
                out.raw("[")?;
                out.attr(&cell.attr)?;
                out.raw(",")?;
                out.alignment(cell.alignment)?;
                out.raw(&format!(",{},{},", cell.row_span, cell.column_span))?;
                out.blocks(&cell.blocks)?;
                out.raw("]")
            })?;
            out.raw("]")
        })
    }

    fn table(&mut self, table: &Table) -> io::Result<()> {
        self.raw("[")?;
        self.attr(&table.attr)?;
        self.raw(",")?;
        self.caption(&table.caption)?;
        self.raw(",")?;
        self.array(&table.columns, |out, column| {
            out.raw("[")?;
            out.alignment(column.alignment)?;
            out.raw(",")?;
            match column.width {
                Some(width) => out.tagged("ColWidth", |out| {
                    // JSON has no spelling for infinities.
                    if width.is_finite() {
                        out.raw(&crate::xml_doc::haskell_double(width))
                    } else {
                        out.raw("null")
                    }
                })?,
                None => out.constant("ColWidthDefault")?,
            }
            out.raw("]")
        })?;
        self.raw(",[")?;
        self.attr(&table.head.attr)?;
        self.raw(",")?;
        self.rows(&table.head.rows)?;
        self.raw("],")?;
        self.array(&table.bodies, |out, body| {
            out.raw("[")?;
            out.attr(&body.attr)?;
            out.raw(&format!(",{},", body.row_head_columns))?;
            out.rows(&body.intermediate_head)?;
            out.raw(",")?;
            out.rows(&body.body_rows)?;
            out.raw("]")
        })?;
        self.raw(",[")?;
        self.attr(&table.foot.attr)?;
        self.raw(",")?;
        self.rows(&table.foot.rows)?;
        self.raw("]]")
    }
}
