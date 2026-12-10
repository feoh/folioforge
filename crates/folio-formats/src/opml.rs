//! OPML outline reader and writer, following the Pandoc OPML 2.0 mapping.
#[path = "opml_writer.rs"]
mod writer;

use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Block, Document, Inline, MetaValue, QuoteType};
use folio_core::resource::ConversionContext;
use quick_xml::{Reader as XmlReader, XmlVersion, events::Event};
use std::collections::BTreeMap;
pub use writer::OpmlWriter;

const MAX_SOURCE_BYTES: usize = 32 * 1024 * 1024;
const MAX_DEPTH: usize = 512;

pub struct OpmlReader;
impl Reader for OpmlReader {
    fn supports_extension(&self, name: &str) -> bool {
        name.eq_ignore_ascii_case("opml")
    }
    fn read(
        &self,
        source: &[u8],
        _: &FormatOptions,
        _: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(FormatError::new(
                "opml",
                format!("input exceeds the {MAX_SOURCE_BYTES} byte limit"),
            ));
        }
        let input = std::str::from_utf8(source)
            .map_err(|e| FormatError::new("opml", format!("input is not UTF-8: {e}")))?;
        read(input)
    }
}

#[derive(Default)]
struct Outline {
    text: Option<String>,
    note: Option<String>,
    children: Vec<Outline>,
}
#[derive(Default)]
struct Frame {
    name: String,
    text: String,
    attrs: BTreeMap<String, String>,
    outline: Option<Outline>,
}

/// Parse OPML into heading levels corresponding to outline depth.
pub fn read(input: &str) -> Result<Document, FormatError> {
    if input.len() > MAX_SOURCE_BYTES {
        return Err(FormatError::new(
            "opml",
            format!("input exceeds the {MAX_SOURCE_BYTES} byte limit"),
        ));
    }
    let mut xml = XmlReader::from_str(input);
    xml.config_mut().trim_text(false);
    let mut stack: Vec<Frame> = Vec::new();
    let mut roots = Vec::new();
    let mut document_element_seen = false;
    let mut document_element_closed = false;
    let mut meta: BTreeMap<String, String> = BTreeMap::new();
    loop {
        match xml.read_event() {
            Ok(Event::Start(e)) => {
                if stack.is_empty() {
                    if document_element_seen {
                        return Err(FormatError::new(
                            "opml",
                            "invalid XML: multiple document elements",
                        ));
                    }
                    document_element_seen = true;
                }
                if stack.len() >= MAX_DEPTH {
                    return Err(FormatError::new(
                        "opml",
                        "XML nesting exceeds the 512 element limit",
                    ));
                }
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                let mut frame = Frame {
                    name,
                    ..Frame::default()
                };
                for attr in e.attributes().with_checks(true) {
                    let attr = attr.map_err(|e| {
                        FormatError::new("opml", format!("invalid XML attribute: {e}"))
                    })?;
                    let key = String::from_utf8_lossy(attr.key.local_name().as_ref())
                        .to_ascii_lowercase();
                    let value = attr
                        .decoded_and_normalized_value(XmlVersion::Implicit1_0, xml.decoder())
                        .map_err(|e| {
                            FormatError::new("opml", format!("invalid XML attribute value: {e}"))
                        })?
                        .into_owned();
                    frame.attrs.insert(key, value);
                }
                if frame.name == "outline" {
                    frame.outline = Some(Outline {
                        text: frame.attrs.get("text").cloned(),
                        note: frame
                            .attrs
                            .get("_note")
                            .or_else(|| frame.attrs.get("note"))
                            .cloned(),
                        children: Vec::new(),
                    });
                }
                stack.push(frame);
            }
            Ok(Event::Empty(e)) => {
                if stack.is_empty() {
                    if document_element_seen {
                        return Err(FormatError::new(
                            "opml",
                            "invalid XML: multiple document elements",
                        ));
                    }
                    document_element_seen = true;
                    document_element_closed = true;
                }
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if name == "outline" {
                    let mut o = Outline::default();
                    for a in e.attributes().with_checks(true) {
                        let a = a.map_err(|e| FormatError::new("opml", e.to_string()))?;
                        let k = String::from_utf8_lossy(a.key.local_name().as_ref())
                            .to_ascii_lowercase();
                        let v = a
                            .decoded_and_normalized_value(XmlVersion::Implicit1_0, xml.decoder())
                            .map_err(|e| FormatError::new("opml", e.to_string()))?
                            .into_owned();
                        if k == "text" {
                            o.text = Some(v.clone());
                        }
                        if k == "_note" || k == "note" {
                            o.note = Some(v);
                        }
                    }
                    push_outline(o, &mut stack, &mut roots);
                }
            }
            Ok(Event::Text(e)) => {
                let decoded = e
                    .decode()
                    .map_err(|e| FormatError::new("opml", e.to_string()))?;
                let unescaped = quick_xml::escape::unescape(&decoded)
                    .map_err(|e| FormatError::new("opml", e.to_string()))?;
                if let Some(f) = stack.last_mut() {
                    f.text.push_str(&unescaped);
                } else if !unescaped.trim().is_empty() {
                    return Err(FormatError::new(
                        "opml",
                        "invalid XML: text outside document element",
                    ));
                }
            }
            Ok(Event::CData(e)) => {
                if let Some(f) = stack.last_mut() {
                    f.text.push_str(
                        &e.decode()
                            .map_err(|e| FormatError::new("opml", e.to_string()))?,
                    );
                } else {
                    return Err(FormatError::new(
                        "opml",
                        "invalid XML: CDATA outside document element",
                    ));
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                let f = stack
                    .pop()
                    .ok_or_else(|| FormatError::new("opml", "unexpected closing tag"))?;
                if f.name != name {
                    return Err(FormatError::new("opml", "mismatched closing tag"));
                }
                if ["title", "ownername", "datemodified"].contains(&f.name.as_str())
                    && !f.text.trim().is_empty()
                {
                    meta.insert(f.name, f.text.trim().to_owned());
                }
                if let Some(o) = f.outline {
                    push_outline(o, &mut stack, &mut roots);
                }
                if stack.is_empty() {
                    document_element_closed = true;
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => (),
            Err(e) => return Err(FormatError::new("opml", format!("invalid XML: {e}"))),
        }
    }
    if !stack.is_empty() || (document_element_seen && !document_element_closed) {
        return Err(FormatError::new("opml", "invalid XML: incomplete document"));
    }
    let mut document = Document::empty();
    document.api_version = vec![1, 23, 1, 2];
    document.metadata.insert(
        "title".into(),
        MetaValue::Inlines(meta.get("title").map(|s| inlines(s)).unwrap_or_default()),
    );
    document.metadata.insert(
        "author".into(),
        MetaValue::List(
            meta.get("ownername")
                .map(|s| vec![MetaValue::Inlines(inlines(s))])
                .unwrap_or_default(),
        ),
    );
    document.metadata.insert(
        "date".into(),
        MetaValue::Inlines(
            meta.get("datemodified")
                .map(|s| inlines(s))
                .unwrap_or_default(),
        ),
    );
    document.blocks = blocks(&roots, 1);
    Ok(document)
}
fn push_outline(o: Outline, stack: &mut [Frame], roots: &mut Vec<Outline>) {
    if let Some(parent) = stack.iter_mut().rev().find_map(|f| f.outline.as_mut()) {
        parent.children.push(o);
    } else {
        roots.push(o);
    }
}
fn blocks(outlines: &[Outline], depth: usize) -> Vec<Block> {
    let mut result = Vec::new();
    for outline in outlines {
        if let Some(text) = &outline.text {
            result.push(Block::Header(
                depth.min(6) as i64,
                folio_core::model::Attr::empty(),
                inlines(text.trim()),
            ));
        }
        if let Some(note) = &outline.note {
            if !note.is_empty() {
                result.extend(note_blocks(note));
            }
        }
        result.extend(blocks(&outline.children, depth + 1));
    }
    result
}
fn inlines(s: &str) -> Vec<Inline> {
    let smart = s.replace("...", "…").replace("---", "—").replace("--", "–");
    let mut out = Vec::new();
    let mut chars = smart.chars().peekable();
    let mut word = String::new();
    let mut previous = None;
    while let Some(ch) = chars.next() {
        if ch.is_whitespace() {
            flush_word(&mut word, &mut out);
            if !out.is_empty() && !matches!(out.last(), Some(Inline::Space)) {
                out.push(Inline::Space);
            }
        } else if ch == '\"' || ch == '\'' {
            let opening = previous.is_none_or(|p: char| !p.is_alphanumeric());
            if opening && chars.peek().is_some_and(|c| c.is_alphanumeric()) {
                flush_word(&mut word, &mut out);
                let quote = if ch == '\"' {
                    QuoteType::DoubleQuote
                } else {
                    QuoteType::SingleQuote
                };
                let mut content = String::new();
                for next in chars.by_ref() {
                    if next == ch {
                        break;
                    }
                    content.push(next);
                }
                out.push(Inline::Quoted(quote, inlines(&content)));
                previous = Some(ch);
            } else {
                word.push(
                    if ch == '\''
                        && previous.is_some_and(|p| p.is_alphanumeric())
                        && chars.peek().is_some_and(|c| c.is_alphanumeric())
                    {
                        '’'
                    } else {
                        ch
                    },
                );
                previous = Some(ch);
            }
        } else {
            word.push(ch);
            previous = Some(ch);
        }
    }
    flush_word(&mut word, &mut out);
    while matches!(out.last(), Some(Inline::Space)) {
        out.pop();
    }
    out
}
fn flush_word(word: &mut String, out: &mut Vec<Inline>) {
    if !word.is_empty() {
        out.push(Inline::Str(std::mem::take(word)));
    }
}

fn html_tag_end(input: &str) -> Option<usize> {
    let mut quote = None;
    for (index, ch) in input.char_indices().skip(1) {
        match (quote, ch) {
            (Some(active), current) if active == current => quote = None,
            (None, '\'' | '"') => quote = Some(ch),
            (None, '>') => return Some(index),
            _ => {}
        }
    }
    None
}

fn note_blocks(note: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut inline = Vec::new();
    let mut plain = String::new();
    let mut rest = note;
    while !rest.is_empty() {
        if let Some(start) = rest.find('<') {
            plain.push_str(&rest[..start]);
            if !plain.is_empty() {
                let trailing_space = plain.chars().last().is_some_and(char::is_whitespace);
                inline.extend(inlines(&plain));
                if trailing_space && !inline.is_empty() {
                    inline.push(Inline::Space);
                }
                plain.clear();
            }
            if let Some(end) = html_tag_end(&rest[start..]) {
                let tag = &rest[start..start + end + 1];
                let name = tag
                    .trim_start_matches('<')
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(
                    name.as_str(),
                    "p" | "div"
                        | "ul"
                        | "ol"
                        | "li"
                        | "blockquote"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                ) {
                    if !inline.is_empty() {
                        blocks.push(Block::Plain(std::mem::take(&mut inline)));
                    }
                    blocks.push(Block::RawBlock("html".into(), tag.into()));
                } else {
                    inline.push(Inline::RawInline("html".into(), tag.into()));
                }
                rest = &rest[start + end + 1..];
            } else {
                plain.push_str(&rest[start..]);
                break;
            }
        } else {
            plain.push_str(rest);
            break;
        }
    }
    if !plain.is_empty() {
        inline.extend(inlines(&plain));
    }
    if !inline.is_empty() {
        blocks.push(Block::Plain(inline));
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outline_nesting_attributes_and_metadata() {
        let doc = read(r#"<opml><head><title>Fish &amp; Chips</title><ownerName>A</ownerName></head><body><outline text="Root &amp; &quot;quoted&quot;"><outline text="Child"><outline text="Leaf"/></outline></outline></body></opml>"#).unwrap();
        assert_eq!(doc.blocks.len(), 3);
        assert!(
            matches!(&doc.blocks[0], Block::Header(1, _, xs) if xs.contains(&Inline::Str("&".into())))
        );
        assert!(matches!(&doc.blocks[1], Block::Header(2, _, _)));
        assert!(matches!(&doc.blocks[2], Block::Header(3, _, _)));
        assert!(doc.metadata.contains_key("title"));
    }
    #[test]
    fn empty_input_and_body_root_match_pandoc_314_snapshots() {
        let empty = read("").unwrap();
        let empty_actual: serde_json::Value =
            serde_json::from_slice(&crate::json::encode(&empty).unwrap()).unwrap();
        let empty_expected: serde_json::Value = serde_json::from_str(include_str!(
            "../tests/compat/opml/reader/empty.expected.json"
        ))
        .unwrap();
        assert_eq!(empty_actual, empty_expected);
        assert!(read(" <!-- empty --> ").unwrap().blocks.is_empty());

        let body = read(r#"<body><outline text="x"/></body>"#).unwrap();
        let body_actual: serde_json::Value =
            serde_json::from_slice(&crate::json::encode(&body).unwrap()).unwrap();
        let body_expected: serde_json::Value = serde_json::from_str(include_str!(
            "../tests/compat/opml/reader/body-root.expected.json"
        ))
        .unwrap();
        assert_eq!(body_actual, body_expected);
    }

    #[test]
    fn malformed_nonempty_xml_is_rejected() {
        assert!(read("text without an element").is_err());
        assert!(read("<opml><body>").is_err());
        assert!(read("<opml/><other/>").is_err());
        assert!(read("<opml/>").unwrap().blocks.is_empty());
    }

    #[test]
    fn public_read_enforces_the_source_byte_limit() {
        let input = "x".repeat(MAX_SOURCE_BYTES + 1);
        assert!(read(&input).unwrap_err().to_string().contains("byte limit"));
    }

    #[test]
    fn html_tag_end_ignores_greater_than_inside_quoted_attributes() {
        let blocks = note_blocks(r#"before <span title="a > b">inside</span> after"#);
        assert!(
            matches!(&blocks[0], Block::Plain(xs) if xs.contains(&Inline::RawInline("html".into(), r#"<span title="a > b">"#.into())) && xs.contains(&Inline::RawInline("html".into(), "</span>".into())))
        );
    }
}
