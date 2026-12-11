//! Versioned Pandoc 1.23.1.2 JSON interchange codec. Every constructor in the
//! core document model is encoded/decoded; malformed and unknown input fails
//! explicitly with a JSON-pointer location and is never silently discarded.
use folio_core::model::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt;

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
fn tagged_value(name: &str) -> Value {
    json!({"t":name})
}
fn attr_out(a: &Attr) -> Value {
    json!([a.identifier, a.classes, a.key_values])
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
fn alignment_out(v: Alignment) -> Value {
    tagged_value(match v {
        Alignment::Default => "AlignDefault",
        Alignment::Left => "AlignLeft",
        Alignment::Right => "AlignRight",
        Alignment::Center => "AlignCenter",
    })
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
            let z = args(&a[0], 3, &format!("{cp}/0"))?;
            Block::OrderedList(
                ListAttributes {
                    start: int(&z[0], &format!("{cp}/0/0"))?,
                    style: enum_value(
                        &z[1],
                        &format!("{cp}/0/1"),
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
                        &format!("{cp}/0/2"),
                        &[
                            ("DefaultDelim", ListNumberDelimiter::DefaultDelim),
                            ("Period", ListNumberDelimiter::Period),
                            ("OneParen", ListNumberDelimiter::OneParen),
                            ("TwoParens", ListNumberDelimiter::TwoParens),
                        ],
                    )?,
                },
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
    let v: Value =
        serde_json::from_slice(bytes).map_err(|e| error("", format!("invalid JSON: {e}")))?;
    let o = v
        .as_object()
        .ok_or_else(|| error("", "document must be an object"))?;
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
    let blocks = items(
        o.get("blocks")
            .ok_or_else(|| error("/blocks", "missing field"))?,
        "/blocks",
        block,
    )?;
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

pub fn encode_to_writer(doc: &Document, writer: &mut impl std::io::Write) -> Result<()> {
    validate_api_version(&doc.api_version)?;
    let mut m = serde_json::Map::new();
    for (k, v) in &doc.metadata {
        m.insert(k.clone(), meta_out(v)?);
    }
    let blocks = doc
        .blocks
        .iter()
        .map(block_out)
        .collect::<Result<Vec<_>>>()?;
    serde_json::to_writer(
        writer,
        &json!({"pandoc-api-version":doc.api_version,"meta":m,"blocks":blocks}),
    )
    .map_err(|e| error("", e.to_string()))
}
fn tag(t: &str, c: Value) -> Value {
    json!({"t":t,"c":c})
}
fn meta_out(v: &MetaValue) -> Result<Value> {
    Ok(match v {
        MetaValue::String(s) => tag("MetaString", json!(s)),
        MetaValue::Bool(b) => tag("MetaBool", json!(b)),
        MetaValue::Inlines(a) => tag(
            "MetaInlines",
            Value::Array(a.iter().map(inline_out).collect::<Result<_>>()?),
        ),
        MetaValue::Blocks(a) => tag(
            "MetaBlocks",
            Value::Array(a.iter().map(block_out).collect::<Result<_>>()?),
        ),
        MetaValue::List(a) => tag(
            "MetaList",
            Value::Array(a.iter().map(meta_out).collect::<Result<_>>()?),
        ),
        MetaValue::Map(m) => tag(
            "MetaMap",
            Value::Object(
                m.iter()
                    .map(|(k, v)| meta_out(v).map(|v| (k.clone(), v)))
                    .collect::<Result<_>>()?,
            ),
        ),
    })
}
fn map_inline(a: &[Inline]) -> Result<Value> {
    Ok(Value::Array(
        a.iter().map(inline_out).collect::<Result<_>>()?,
    ))
}
fn map_block(a: &[Block]) -> Result<Value> {
    Ok(Value::Array(
        a.iter().map(block_out).collect::<Result<_>>()?,
    ))
}
fn citation_out(c: &Citation) -> Result<Value> {
    Ok(
        json!({"citationId":c.id,"citationPrefix":map_inline(&c.prefix)?,"citationSuffix":map_inline(&c.suffix)?,"citationMode":tagged_value(match c.mode{CitationMode::AuthorInText=>"AuthorInText",CitationMode::SuppressAuthor=>"SuppressAuthor",CitationMode::NormalCitation=>"NormalCitation"}),"citationNoteNum":c.note_number,"citationHash":c.hash}),
    )
}
fn inline_out(v: &Inline) -> Result<Value> {
    Ok(match v {
        Inline::Str(s) => tag("Str", json!(s)),
        Inline::Space => tagged_value("Space"),
        Inline::SoftBreak => tagged_value("SoftBreak"),
        Inline::LineBreak => tagged_value("LineBreak"),
        Inline::Emph(a) => tag("Emph", map_inline(a)?),
        Inline::Underline(a) => tag("Underline", map_inline(a)?),
        Inline::Strong(a) => tag("Strong", map_inline(a)?),
        Inline::Strikeout(a) => tag("Strikeout", map_inline(a)?),
        Inline::Superscript(a) => tag("Superscript", map_inline(a)?),
        Inline::Subscript(a) => tag("Subscript", map_inline(a)?),
        Inline::SmallCaps(a) => tag("SmallCaps", map_inline(a)?),
        Inline::Quoted(q, a) => tag(
            "Quoted",
            json!([
                tagged_value(match q {
                    QuoteType::SingleQuote => "SingleQuote",
                    QuoteType::DoubleQuote => "DoubleQuote",
                }),
                map_inline(a)?
            ]),
        ),
        Inline::Cite(c, a) => tag(
            "Cite",
            json!([
                c.iter().map(citation_out).collect::<Result<Vec<_>>>()?,
                map_inline(a)?
            ]),
        ),
        Inline::Code(a, s) => tag("Code", json!([attr_out(a), s])),
        Inline::Math(m, s) => tag(
            "Math",
            json!([
                tagged_value(match m {
                    MathType::DisplayMath => "DisplayMath",
                    MathType::InlineMath => "InlineMath",
                }),
                s
            ]),
        ),
        Inline::RawInline(f, s) => tag("RawInline", json!([f, s])),
        Inline::Link(a, l, t) => tag(
            "Link",
            json!([attr_out(a), map_inline(l)?, [t.url, t.title]]),
        ),
        Inline::Image(a, l, t) => tag(
            "Image",
            json!([attr_out(a), map_inline(l)?, [t.url, t.title]]),
        ),
        Inline::Note(b) => tag("Note", map_block(b)?),
        Inline::Span(a, l) => tag("Span", json!([attr_out(a), map_inline(l)?])),
    })
}
fn caption_out(c: &Caption) -> Result<Value> {
    Ok(json!([
        c.short.as_ref().map(|x| map_inline(x)).transpose()?,
        map_block(&c.long)?
    ]))
}
fn row_out(r: &Row) -> Result<Value> {
    Ok(json!([
        attr_out(&r.attr),
        r.cells.iter().map(cell_out).collect::<Result<Vec<_>>>()?
    ]))
}
fn cell_out(c: &Cell) -> Result<Value> {
    Ok(json!([
        attr_out(&c.attr),
        alignment_out(c.alignment),
        c.row_span,
        c.column_span,
        map_block(&c.blocks)?
    ]))
}
fn table_out(t: &Table) -> Result<Value> {
    Ok(json!([
        attr_out(&t.attr),
        caption_out(&t.caption)?,
        t.columns
            .iter()
            .map(|c| json!([
                alignment_out(c.alignment),
                c.width
                    .map(|w| tag("ColWidth", json!(w)))
                    .unwrap_or_else(|| tagged_value("ColWidthDefault"))
            ]))
            .collect::<Vec<_>>(),
        [
            attr_out(&t.head.attr),
            t.head
                .rows
                .iter()
                .map(row_out)
                .collect::<Result<Vec<_>>>()?
        ],
        t.bodies
            .iter()
            .map(|b| Ok(json!([
                attr_out(&b.attr),
                b.row_head_columns,
                b.intermediate_head
                    .iter()
                    .map(row_out)
                    .collect::<Result<Vec<_>>>()?,
                b.body_rows
                    .iter()
                    .map(row_out)
                    .collect::<Result<Vec<_>>>()?
            ])))
            .collect::<Result<Vec<_>>>()?,
        [
            attr_out(&t.foot.attr),
            t.foot
                .rows
                .iter()
                .map(row_out)
                .collect::<Result<Vec<_>>>()?
        ]
    ]))
}
fn block_out(v: &Block) -> Result<Value> {
    Ok(match v {
        Block::Plain(a) => tag("Plain", map_inline(a)?),
        Block::Para(a) => tag("Para", map_inline(a)?),
        Block::LineBlock(a) => tag(
            "LineBlock",
            Value::Array(a.iter().map(|x| map_inline(x)).collect::<Result<_>>()?),
        ),
        Block::CodeBlock(a, s) => tag("CodeBlock", json!([attr_out(a), s])),
        Block::RawBlock(f, s) => tag("RawBlock", json!([f, s])),
        Block::BlockQuote(a) => tag("BlockQuote", map_block(a)?),
        Block::BulletList(items) => tag(
            "BulletList",
            Value::Array(items.iter().map(|x| map_block(x)).collect::<Result<_>>()?),
        ),
        Block::OrderedList(a, items) => tag(
            "OrderedList",
            json!([
                [
                    a.start,
                    tagged_value(match a.style {
                        ListNumberStyle::DefaultStyle => "DefaultStyle",
                        ListNumberStyle::Example => "Example",
                        ListNumberStyle::Decimal => "Decimal",
                        ListNumberStyle::LowerRoman => "LowerRoman",
                        ListNumberStyle::UpperRoman => "UpperRoman",
                        ListNumberStyle::LowerAlpha => "LowerAlpha",
                        ListNumberStyle::UpperAlpha => "UpperAlpha",
                    }),
                    tagged_value(match a.delimiter {
                        ListNumberDelimiter::DefaultDelim => "DefaultDelim",
                        ListNumberDelimiter::Period => "Period",
                        ListNumberDelimiter::OneParen => "OneParen",
                        ListNumberDelimiter::TwoParens => "TwoParens",
                    })
                ],
                items
                    .iter()
                    .map(|x| map_block(x))
                    .collect::<Result<Vec<_>>>()?
            ]),
        ),
        Block::DefinitionList(items) => tag(
            "DefinitionList",
            Value::Array(
                items
                    .iter()
                    .map(|(term, defs)| {
                        Ok(json!([
                            map_inline(term)?,
                            defs.iter()
                                .map(|x| map_block(x))
                                .collect::<Result<Vec<_>>>()?
                        ]))
                    })
                    .collect::<Result<_>>()?,
            ),
        ),
        Block::Header(n, a, x) => tag("Header", json!([n, attr_out(a), map_inline(x)?])),
        Block::HorizontalRule => tagged_value("HorizontalRule"),
        Block::Table(t) => tag("Table", table_out(t)?),
        Block::Figure(a, c, b) => tag(
            "Figure",
            json!([attr_out(a), caption_out(c)?, map_block(b)?]),
        ),
        Block::Div(a, b) => tag("Div", json!([attr_out(a), map_block(b)?])),
    })
}
