//! OPML outline reader, following the Pandoc OPML 2.0 outline mapping.
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Block, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;
use quick_xml::{Reader as XmlReader, events::Event};
use std::collections::BTreeMap;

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
    let mut xml = XmlReader::from_str(input);
    xml.config_mut().trim_text(false);
    let mut stack: Vec<Frame> = Vec::new();
    let mut roots = Vec::new();
    let mut meta: BTreeMap<String, String> = BTreeMap::new();
    loop {
        match xml.read_event() {
            Ok(Event::Start(e)) => {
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
                        .decode_and_unescape_value(xml.decoder())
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
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if name == "outline" {
                    let mut o = Outline::default();
                    for a in e.attributes().with_checks(true) {
                        let a = a.map_err(|e| FormatError::new("opml", e.to_string()))?;
                        let k = String::from_utf8_lossy(a.key.local_name().as_ref())
                            .to_ascii_lowercase();
                        let v = a
                            .decode_and_unescape_value(xml.decoder())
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
                if let Some(f) = stack.last_mut() {
                    f.text.push_str(
                        &e.decode()
                            .map_err(|e| FormatError::new("opml", e.to_string()))?,
                    );
                }
            }
            Ok(Event::CData(e)) => {
                if let Some(f) = stack.last_mut() {
                    f.text.push_str(
                        &e.decode()
                            .map_err(|e| FormatError::new("opml", e.to_string()))?,
                    );
                }
            }
            Ok(Event::End(_)) => {
                let f = stack
                    .pop()
                    .ok_or_else(|| FormatError::new("opml", "unexpected closing tag"))?;
                if ["title", "ownername", "datecreated"].contains(&f.name.as_str())
                    && !f.text.trim().is_empty()
                {
                    meta.insert(f.name, f.text.trim().to_owned());
                }
                if let Some(o) = f.outline {
                    push_outline(o, &mut stack, &mut roots);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => (),
            Err(e) => return Err(FormatError::new("opml", format!("invalid XML: {e}"))),
        }
    }
    if !stack.is_empty() {
        return Err(FormatError::new("opml", "invalid XML: truncated document"));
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
            meta.get("datecreated")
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
            if !text.is_empty() {
                result.push(Block::Header(
                    depth.min(6) as i64,
                    folio_core::model::Attr::empty(),
                    inlines(text),
                ));
            }
        }
        if let Some(note) = &outline.note {
            if !note.is_empty() {
                result.push(Block::Para(inlines(note)));
            }
        }
        result.extend(blocks(&outline.children, depth + 1));
    }
    result
}
fn inlines(s: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    for (i, word) in s.split_whitespace().enumerate() {
        if i > 0 {
            out.push(Inline::Space);
        }
        out.push(Inline::Str(word.to_owned()));
    }
    out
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
    fn empty_is_empty_and_truncated_xml_fails() {
        assert!(read("").unwrap().blocks.is_empty());
        assert!(read("<opml><body>").is_err());
    }
}
