//! Reader for Pandoc's native XML AST format.
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tab_options::normalize_source;
use folio_core::{model::*, resource::ConversionContext};
use quick_xml::{Reader as XmlReader, XmlVersion, events::Event};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
struct Node {
    name: String,
    attrs: Attributes,
    content: Vec<Content>,
}
#[derive(Clone, Debug, Default)]
struct Attributes(Vec<(String, String)>);
impl Attributes {
    fn get(&self, key: &str) -> Option<&String> {
        self.0
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }
    fn iter(&self) -> impl Iterator<Item = (&String, &String)> {
        self.0.iter().map(|(key, value)| (key, value))
    }
    fn insert(&mut self, key: String, value: String) {
        self.0.push((key, value));
    }
}
#[derive(Clone, Debug)]
enum Content {
    Text(String),
    Node(Node),
}
fn parse(source: &[u8], context: &ConversionContext) -> Result<Node, FormatError> {
    if source.len() as u64 > context.max_input_bytes() {
        return Err(fail("XML input exceeds configured byte limit"));
    }
    let limits = context.validation_limits();
    let mut nodes = 0usize;
    let mut reader = XmlReader::from_reader(source);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Node> = Vec::new();
    let mut root = Some(Node {
        name: "__fragment".into(),
        attrs: Attributes::default(),
        content: Vec::new(),
    });
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if stack.len() >= limits.max_depth {
                    return Err(fail("XML nesting limit exceeded"));
                }
                nodes = nodes
                    .checked_add(1)
                    .ok_or_else(|| fail("XML node limit exceeded"))?;
                if nodes > limits.max_nodes {
                    return Err(fail("XML node limit exceeded"));
                }
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let attrs = attributes(&e, reader.decoder())?;
                stack.push(Node {
                    name,
                    attrs,
                    content: Vec::new(),
                });
            }
            Ok(Event::Empty(e)) => {
                if stack.len() >= limits.max_depth {
                    return Err(fail("XML nesting limit exceeded"));
                }
                nodes = nodes
                    .checked_add(1)
                    .ok_or_else(|| fail("XML node limit exceeded"))?;
                if nodes > limits.max_nodes {
                    return Err(fail("XML node limit exceeded"));
                }
                let node = Node {
                    name: String::from_utf8_lossy(e.name().as_ref()).into_owned(),
                    attrs: attributes(&e, reader.decoder())?,
                    content: Vec::new(),
                };
                push(node, &mut stack, &mut root)?;
            }
            Ok(Event::Text(e)) => {
                if let Some(node) = stack.last_mut() {
                    let text = e
                        .xml_content(XmlVersion::Implicit1_0)
                        .map_err(|e| fail(format!("invalid XML text: {e}")))?;
                    node.content.push(Content::Text(text.into_owned()));
                }
            }
            Ok(Event::CData(e)) => {
                if let Some(node) = stack.last_mut() {
                    let text = e
                        .decode()
                        .map_err(|e| fail(format!("invalid XML CDATA: {e}")))?;
                    node.content.push(Content::Text(text.into_owned()));
                }
            }
            Ok(Event::End(_)) => {
                let node = stack
                    .pop()
                    .ok_or_else(|| fail("unexpected closing element"))?;
                push(node, &mut stack, &mut root)?;
            }
            Ok(Event::Eof) => break,
            Ok(Event::GeneralRef(e)) => {
                if let Some(node) = stack.last_mut() {
                    let name = e
                        .decode()
                        .map_err(|e| fail(format!("invalid entity reference: {e}")))?;
                    let value = if let Some(ch) = e
                        .resolve_char_ref()
                        .map_err(|e| fail(format!("invalid character reference: {e}")))?
                    {
                        ch.to_string()
                    } else {
                        match name.as_ref() {
                            "amp" => "&".into(),
                            "lt" => "<".into(),
                            "gt" => ">".into(),
                            "apos" => "'".into(),
                            "quot" => "\"".into(),
                            _ => return Err(fail(format!("unknown entity &{name};"))),
                        }
                    };
                    node.content.push(Content::Text(value));
                }
            }
            Ok(Event::Decl(_) | Event::Comment(_) | Event::PI(_) | Event::DocType(_)) => {}
            Err(e) => return Err(fail(format!("malformed XML: {e}"))),
        }
    }
    if !stack.is_empty() {
        return Err(fail("truncated XML document"));
    }
    let mut root = root.ok_or_else(|| fail("empty XML document"))?;
    if root.content.is_empty() {
        return Err(fail("empty XML document"));
    }
    if root.content.len() == 1 {
        if let Content::Node(node) = root.content.remove(0) {
            return Ok(node);
        }
    }
    Ok(root)
}
fn push(node: Node, stack: &mut [Node], root: &mut Option<Node>) -> Result<(), FormatError> {
    if let Some(parent) = stack.last_mut() {
        parent.content.push(Content::Node(node));
    } else if let Some(root) = root.as_mut() {
        root.content.push(Content::Node(node));
    } else {
        return Err(fail("XML document has no root"));
    }
    Ok(())
}
fn attributes(
    e: &quick_xml::events::BytesStart<'_>,
    decoder: quick_xml::encoding::Decoder,
) -> Result<Attributes, FormatError> {
    let mut attrs = Attributes::default();
    for item in e.attributes().with_checks(true) {
        let a = item.map_err(|e| fail(format!("invalid XML attribute: {e}")))?;
        let key = String::from_utf8_lossy(a.key.as_ref()).into_owned();
        let value = a
            .decoded_and_normalized_value(XmlVersion::Implicit1_0, decoder)
            .map_err(|e| fail(format!("invalid XML attribute value: {e}")))?
            .into_owned();
        attrs.insert(key, value);
    }
    Ok(attrs)
}
fn fail(message: impl Into<String>) -> FormatError {
    FormatError::new("xml", message)
}
fn resolve_images(
    node: &Node,
    context: &mut ConversionContext,
    assets: &mut Vec<folio_core::model::MediaAsset>,
) -> Result<(), FormatError> {
    if node.name == "Image" {
        if let Some(target) = node.attrs.get("src") {
            match context.resolve(target) {
                Ok(folio_core::resource::ResolvedResource::Embedded { asset, .. }) => {
                    assets.push(asset);
                }
                Ok(folio_core::resource::ResolvedResource::Remote(_)) => {}
                Err(error)
                    if matches!(
                        error.code,
                        folio_core::model::DiagnosticCode::ResourceNotFound
                            | folio_core::model::DiagnosticCode::ResourceDenied
                    ) =>
                {
                    context.warn(error.code, error.message, error.cause);
                }
                Err(error) => return Err(fail(error.to_string())),
            }
        }
    }
    for child in children(node) {
        resolve_images(child, context, assets)?;
    }
    Ok(())
}
fn children(n: &Node) -> Vec<&Node> {
    n.content
        .iter()
        .filter_map(|c| {
            if let Content::Node(n) = c {
                Some(n)
            } else {
                None
            }
        })
        .collect()
}
fn text(n: &Node) -> String {
    n.content
        .iter()
        .filter_map(|c| {
            if let Content::Text(s) = c {
                Some(s.as_str())
            } else {
                None
            }
        })
        .collect()
}
fn attr(n: &Node) -> Attr {
    let classes = n
        .attrs
        .get("class")
        .map(|s| s.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default();
    let key_values = n
        .attrs
        .iter()
        .filter(|(k, _)| {
            ![
                "id",
                "class",
                "level",
                "quote-type",
                "math-type",
                "format",
                "href",
                "src",
                "title",
                "start",
                "number-style",
                "number-delim",
                "row-head-columns",
                "alignment",
                "rowspan",
                "colspan",
                "row-span",
                "col-span",
                "width",
                "col-width",
            ]
            .contains(&k.as_str())
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Attr {
        identifier: n.attrs.get("id").cloned().unwrap_or_default(),
        classes,
        key_values,
    }
}
fn inlines(n: &Node) -> Result<Vec<Inline>, FormatError> {
    let mut out = Vec::new();
    for c in &n.content {
        match c {
            Content::Text(s) => {
                let mut part = String::new();
                let mut was_space = None;
                for ch in s.chars() {
                    let whitespace = ch.is_whitespace();
                    if was_space.is_some_and(|old| old != whitespace) {
                        if was_space == Some(true) {
                            out.push(Inline::Space)
                        } else {
                            out.push(Inline::Str(std::mem::take(&mut part)))
                        }
                    }
                    if whitespace {
                        if was_space != Some(true) {
                            part.clear()
                        }
                    } else {
                        part.push(ch)
                    }
                    was_space = Some(whitespace);
                }
                if was_space == Some(true) {
                    out.push(Inline::Space)
                } else if !part.is_empty() {
                    out.push(Inline::Str(part));
                }
            }
            Content::Node(x) => {
                let nested = if x.name == "Note" || x.name == "Cite" {
                    Vec::new()
                } else {
                    inlines(x)?
                };
                let v = match x.name.as_str() {
                    "Str" => {
                        Inline::Str(x.attrs.get("content").cloned().unwrap_or_else(|| text(x)))
                    }
                    "Space" => Inline::Space,
                    "SoftBreak" => Inline::SoftBreak,
                    "LineBreak" => Inline::LineBreak,
                    "Emph" => Inline::Emph(nested),
                    "Underline" => Inline::Underline(nested),
                    "Strong" => Inline::Strong(nested),
                    "Strikeout" => Inline::Strikeout(nested),
                    "Superscript" => Inline::Superscript(nested),
                    "Subscript" => Inline::Subscript(nested),
                    "SmallCaps" => Inline::SmallCaps(nested),
                    "Quoted" => Inline::Quoted(
                        if x.attrs.get("quote-type").map(String::as_str) == Some("SingleQuote") {
                            QuoteType::SingleQuote
                        } else {
                            QuoteType::DoubleQuote
                        },
                        nested,
                    ),
                    "Code" => Inline::Code(attr(x), text(x)),
                    "Math" => Inline::Math(
                        if x.attrs.get("math-type").map(String::as_str) == Some("DisplayMath") {
                            MathType::DisplayMath
                        } else {
                            MathType::InlineMath
                        },
                        text(x),
                    ),
                    "RawInline" => Inline::RawInline(
                        x.attrs.get("format").cloned().unwrap_or_default(),
                        text(x),
                    ),
                    "Link" | "Image" => {
                        let target = Target {
                            url: x
                                .attrs
                                .get(if x.name == "Link" { "href" } else { "src" })
                                .cloned()
                                .unwrap_or_default(),
                            title: x.attrs.get("title").cloned().unwrap_or_default(),
                        };
                        if x.name == "Link" {
                            Inline::Link(attr(x), nested, target)
                        } else {
                            Inline::Image(attr(x), nested, target)
                        }
                    }
                    "Span" => Inline::Span(attr(x), nested),
                    "Note" => Inline::Note(blocks(x)?),
                    "Cite" => Inline::Cite(
                        citations(x)?,
                        inlines(&Node {
                            name: x.name.clone(),
                            attrs: x.attrs.clone(),
                            content: x
                                .content
                                .iter()
                                .filter(|c| !matches!(c,Content::Node(n) if n.name=="citations"))
                                .cloned()
                                .collect(),
                        })?,
                    ),
                    other => return Err(fail(format!("unsupported inline constructor {other}"))),
                };
                out.push(v);
            }
        }
    }
    Ok(out)
}
fn citations(n: &Node) -> Result<Vec<Citation>, FormatError> {
    let mut out = Vec::new();
    for c in descendants(n, "Citation") {
        let kids = children(c);
        let prefix = kids
            .iter()
            .find(|n| n.name == "prefix")
            .map(|n| inlines(n))
            .transpose()?
            .unwrap_or_default();
        let suffix = kids
            .iter()
            .find(|n| n.name == "suffix")
            .map(|n| inlines(n))
            .transpose()?
            .unwrap_or_default();
        out.push(Citation {
            id: c.attrs.get("id").cloned().unwrap_or_default(),
            mode: match c.attrs.get("mode").map(String::as_str) {
                Some("AuthorInText") => CitationMode::AuthorInText,
                Some("SuppressAuthor") => CitationMode::SuppressAuthor,
                _ => CitationMode::NormalCitation,
            },
            prefix,
            suffix,
            note_number: num(c, "note-num", 0)?,
            hash: num(c, "hash", 0)?,
        });
    }
    Ok(out)
}
fn descendants<'a>(n: &'a Node, name: &str) -> Vec<&'a Node> {
    let mut out = Vec::new();
    for c in children(n) {
        if c.name == name {
            out.push(c)
        } else {
            out.extend(descendants(c, name));
        }
    }
    out
}
fn num(n: &Node, key: &str, default: i64) -> Result<i64, FormatError> {
    n.attrs
        .get(key)
        .map(|s| s.parse().map_err(|_| fail(format!("invalid {key}"))))
        .unwrap_or(Ok(default))
}
fn blocks(n: &Node) -> Result<Vec<Block>, FormatError> {
    let mut out = Vec::new();
    for x in children(n) {
        out.push(match x.name.as_str() {
            "Plain" => Block::Plain(inlines(x)?),
            "Para" => Block::Para(inlines(x)?),
            "LineBlock" => Block::LineBlock(
                children(x)
                    .iter()
                    .map(|l| inlines(l))
                    .collect::<Result<_, _>>()?,
            ),
            "CodeBlock" => Block::CodeBlock(attr(x), text(x)),
            "RawBlock" => {
                Block::RawBlock(x.attrs.get("format").cloned().unwrap_or_default(), text(x))
            }
            "BlockQuote" => Block::BlockQuote(blocks(x)?),
            "BulletList" => Block::BulletList(items(x)?),
            "OrderedList" => Block::OrderedList(
                ListAttributes {
                    start: num(x, "start", 1)?,
                    style: style(x),
                    delimiter: delimiter(x),
                },
                items(x)?,
            ),
            "Header" => Block::Header(num(x, "level", 1)?, attr(x), inlines(x)?),
            "HorizontalRule" => Block::HorizontalRule,
            "Div" => Block::Div(attr(x), blocks(x)?),
            "DefinitionList" => Block::DefinitionList(definitions(x)?),
            "Table" => Block::Table(Box::new(table(x)?)),
            "Figure" => figure(x)?,
            other => return Err(fail(format!("unsupported block constructor {other}"))),
        });
    }
    Ok(out)
}
fn items(n: &Node) -> Result<Vec<Vec<Block>>, FormatError> {
    children(n)
        .iter()
        .filter(|x| x.name == "item")
        .map(|x| blocks(x))
        .collect()
}
fn style(n: &Node) -> ListNumberStyle {
    match n.attrs.get("number-style").map(String::as_str) {
        Some("Example") => ListNumberStyle::Example,
        Some("Decimal") => ListNumberStyle::Decimal,
        Some("LowerRoman") => ListNumberStyle::LowerRoman,
        Some("UpperRoman") => ListNumberStyle::UpperRoman,
        Some("LowerAlpha") => ListNumberStyle::LowerAlpha,
        Some("UpperAlpha") => ListNumberStyle::UpperAlpha,
        _ => ListNumberStyle::DefaultStyle,
    }
}
fn delimiter(n: &Node) -> ListNumberDelimiter {
    match n.attrs.get("number-delim").map(String::as_str) {
        Some("Period") => ListNumberDelimiter::Period,
        Some("OneParen") => ListNumberDelimiter::OneParen,
        Some("TwoParens") => ListNumberDelimiter::TwoParens,
        _ => ListNumberDelimiter::DefaultDelim,
    }
}
/// One definition-list item: the term and its definitions.
type Definition = (Vec<Inline>, Vec<Vec<Block>>);

fn definitions(n: &Node) -> Result<Vec<Definition>, FormatError> {
    children(n)
        .iter()
        .filter(|i| i.name == "item")
        .map(|i| {
            let k = children(i);
            let term = k
                .iter()
                .find(|x| x.name == "term")
                .map(|x| inlines(x))
                .transpose()?
                .unwrap_or_default();
            let defs = k
                .iter()
                .filter(|x| x.name == "def")
                .map(|d| blocks(d))
                .collect::<Result<Vec<_>, _>>()?;
            Ok((term, defs))
        })
        .collect()
}
fn figure(n: &Node) -> Result<Block, FormatError> {
    let kids = children(n);
    let caption = kids
        .iter()
        .find(|x| x.name == "Caption")
        .map(|x| caption(x))
        .transpose()?
        .unwrap_or(Caption {
            short: None,
            long: vec![],
        });
    let content = Node {
        name: "blocks".into(),
        attrs: Attributes::default(),
        content: kids
            .iter()
            .filter(|x| x.name != "Caption")
            .map(|x| Content::Node((*x).clone()))
            .collect(),
    };
    Ok(Block::Figure(attr(n), caption, blocks(&content)?))
}
fn caption(n: &Node) -> Result<Caption, FormatError> {
    let short = children(n)
        .iter()
        .find(|x| x.name == "short")
        .map(|x| inlines(x))
        .transpose()?;
    let long = children(n)
        .iter()
        .find(|x| x.name == "long")
        .map(|x| blocks(x))
        .transpose()?
        .unwrap_or_default();
    Ok(Caption { short, long })
}
fn table(n: &Node) -> Result<Table, FormatError> {
    let c = children(n);
    let caption = c
        .iter()
        .find(|x| x.name == "Caption")
        .map(|x| caption(x))
        .transpose()?
        .unwrap_or(Caption {
            short: None,
            long: vec![],
        });
    let columns = c
        .iter()
        .find(|x| x.name == "colspecs")
        .map(|x| {
            children(x)
                .iter()
                .map(|s| ColumnSpec {
                    alignment: alignment(
                        s.attrs
                            .get("alignment")
                            .map(String::as_str)
                            .unwrap_or("AlignDefault"),
                    ),
                    width: s
                        .attrs
                        .get("col-width")
                        .and_then(|v| v.parse().ok())
                        .filter(|v: &f64| *v > 0.0),
                })
                .collect()
        })
        .unwrap_or_default();
    let head = match c.iter().find(|x| x.name == "TableHead") {
        Some(x) => TableHead {
            attr: attr(x),
            rows: rows(x)?,
        },
        None => TableHead {
            attr: Attr::empty(),
            rows: vec![],
        },
    };
    let foot = match c.iter().find(|x| x.name == "TableFoot") {
        Some(x) => TableFoot {
            attr: attr(x),
            rows: rows(x)?,
        },
        None => TableFoot {
            attr: Attr::empty(),
            rows: vec![],
        },
    };
    let bodies = c
        .iter()
        .filter(|x| x.name == "TableBody")
        .map(|x| {
            let k = children(x);
            Ok(TableBody {
                attr: attr(x),
                row_head_columns: num(x, "row-head-columns", 0)?,
                intermediate_head: k
                    .iter()
                    .find(|n| n.name == "header")
                    .map(|n| rows(n))
                    .transpose()?
                    .unwrap_or_default(),
                body_rows: k
                    .iter()
                    .find(|n| n.name == "body")
                    .map(|n| rows(n))
                    .transpose()?
                    .unwrap_or_default(),
            })
        })
        .collect::<Result<Vec<_>, FormatError>>()?;
    Ok(Table {
        attr: attr(n),
        caption,
        columns,
        head,
        bodies,
        foot,
    })
}
fn rows(n: &Node) -> Result<Vec<Row>, FormatError> {
    descendants(n, "Row")
        .iter()
        .map(|r| {
            let cells = children(r)
                .iter()
                .filter(|x| x.name == "Cell")
                .map(|c| {
                    Ok(Cell {
                        attr: attr(c),
                        alignment: alignment(
                            c.attrs
                                .get("alignment")
                                .map(String::as_str)
                                .unwrap_or("AlignDefault"),
                        ),
                        row_span: num(c, "row-span", 1)?,
                        column_span: num(c, "col-span", 1)?,
                        blocks: blocks(c)?,
                    })
                })
                .collect::<Result<Vec<_>, FormatError>>()?;
            Ok(Row {
                attr: attr(r),
                cells,
            })
        })
        .collect()
}
fn alignment(s: &str) -> Alignment {
    match s {
        "AlignLeft" => Alignment::Left,
        "AlignRight" => Alignment::Right,
        "AlignCenter" => Alignment::Center,
        _ => Alignment::Default,
    }
}
fn meta(n: &Node) -> Result<MetaValue, FormatError> {
    Ok(match n.name.as_str() {
        "MetaMap" => {
            let mut m = BTreeMap::new();
            for e in children(n) {
                if e.name == "entry" {
                    let key = e
                        .attrs
                        .get("key")
                        .cloned()
                        .or_else(|| {
                            children(e)
                                .iter()
                                .find(|x| x.name == "key")
                                .map(|x| text(x))
                        })
                        .unwrap_or_default();
                    if let Some(v) = children(e).last() {
                        m.insert(key, meta(v)?);
                    }
                }
            }
            MetaValue::Map(m)
        }
        "MetaList" => MetaValue::List(
            children(n)
                .iter()
                .map(|x| meta(x))
                .collect::<Result<_, _>>()?,
        ),
        "MetaBool" => MetaValue::Bool(
            n.attrs
                .get("value")
                .map(|v| v == "true")
                .unwrap_or_else(|| text(n).trim() == "true"),
        ),
        "MetaString" => MetaValue::String(text(n)),
        "MetaInlines" => MetaValue::Inlines(inlines(n)?),
        "MetaBlocks" => MetaValue::Blocks(blocks(n)?),
        other => return Err(fail(format!("unsupported metadata constructor {other}"))),
    })
}

pub struct XmlAstReader;
impl Reader for XmlAstReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let normalized = std::str::from_utf8(source)
            .ok()
            .map(|source| {
                normalize_source(
                    source,
                    options.tab_stop.unwrap_or(4),
                    options.preserve_tabs,
                    "xml",
                    usize::try_from(context.max_input_bytes()).unwrap_or(usize::MAX),
                )
                .map_err(fail)
            })
            .transpose()?;
        let source = normalized.as_deref().map_or(source, str::as_bytes);
        let root = parse(source, context)?;
        let mut assets = Vec::new();
        resolve_images(&root, context, &mut assets)?;
        let fragment;
        let (meta_node, block_node) = if root.name == "Pandoc" {
            let c = children(&root);
            (
                c.iter().find(|x| x.name == "meta").copied(),
                c.iter().find(|x| x.name == "blocks").copied(),
            )
        } else if root.name == "__fragment" {
            (None, Some(&root))
        } else {
            fragment = Node {
                name: "blocks".into(),
                attrs: Attributes::default(),
                content: vec![Content::Node(root.clone())],
            };
            (None, Some(&fragment))
        };
        let mut doc = Document::empty();
        for asset in assets {
            let logical_path = asset
                .logical_paths
                .first()
                .cloned()
                .ok_or_else(|| fail("resolved image has no logical media path"))?;
            let digest = asset.digest;
            doc.media
                .insert(asset)
                .map_err(|error| fail(error.to_string()))?;
            doc.media_references
                .push(folio_core::model::MediaReference {
                    logical_path,
                    digest,
                });
        }
        doc.api_version = root
            .attrs
            .get("api-version")
            .map(|s| {
                s.split(',')
                    .map(|v| v.parse::<u64>().map_err(|_| fail("invalid api-version")))
                    .collect()
            })
            .transpose()?
            .unwrap_or_default();
        if let Some(m) = meta_node {
            for e in children(m) {
                let key = e.attrs.get("key").cloned().unwrap_or_default();
                if let Some(v) = children(e).first() {
                    doc.metadata.insert(key, meta(v)?);
                }
            }
        }
        if let Some(b) = block_node {
            doc.blocks = blocks(b)?;
        }
        Ok(doc)
    }
}
