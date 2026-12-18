//! FictionBook 2 (FB2) reader and writer.
pub mod writer;
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tab_options::normalize_source;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use folio_core::model::{
    Attr, Block, ContentDigest, Document, Inline, MediaAsset, MediaReference, MetaValue, Target,
};
use folio_core::resource::ConversionContext;
use quick_xml::Reader as XmlReader;
use quick_xml::events::Event;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Default, Debug)]
struct Element {
    name: String,
    xml_name: String,
    attrs: BTreeMap<String, String>,
    text: String,
    children: Vec<Element>,
    content: Vec<Content>,
}
#[derive(Clone, Debug)]
enum Content {
    Text(String),
    Child(Element),
}

pub struct Fb2Reader;
impl Reader for Fb2Reader {
    fn supports_extension(&self, name: &str) -> bool {
        name == "fb2"
    }
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context
            .check_input_size(source.len())
            .map_err(|e| FormatError::new("fb2", e.to_string()))?;
        let source = std::str::from_utf8(source)
            .map_err(|e| FormatError::new("fb2", format!("input is not UTF-8: {e}")))?;
        let source = normalize_source(
            source,
            options.tab_stop.unwrap_or(4),
            options.preserve_tabs,
            "fb2",
            usize::try_from(context.max_input_bytes()).unwrap_or(usize::MAX),
        )
        .map_err(|e| FormatError::new("fb2", e))?;
        context
            .check_input_size(source.len())
            .map_err(|e| FormatError::new("fb2", e.to_string()))?;
        let root = parse(source.as_bytes(), context.validation_limits())
            .map_err(|e| FormatError::new("fb2", e))?;
        if root.name != "FictionBook" {
            return Err(FormatError::new("fb2", "expected FictionBook root element"));
        }
        let mut doc = Document {
            api_version: vec![1, 23, 1, 2],
            ..Document::empty()
        };
        let mut binaries = BTreeMap::new();
        for node in &root.children {
            if node.name == "binary" {
                if let Some(id) = node.attrs.get("id") {
                    let bytes = decode_base64(&node.text)
                        .ok_or_else(|| FormatError::new("fb2", "invalid embedded base64 data"))?;
                    let asset = context
                        .register_internal(
                            id.clone(),
                            node.attrs.get("content-type").cloned(),
                            bytes,
                        )
                        .map_err(|e| FormatError::new("fb2", e.to_string()))?;
                    binaries.insert(id.clone(), (asset.media_type, asset.bytes.to_vec()));
                }
            }
        }
        if let Some(desc) = child(&root, "description") {
            if let Some(title) = child(desc, "title-info") {
                metadata(title, &mut doc.metadata);
            }
        }
        let notes = root
            .children
            .iter()
            .find(|n| n.name == "body" && n.attrs.get("name").is_some_and(|v| v == "notes"))
            .map(note_sections)
            .unwrap_or_default();
        if let Some(body) = root
            .children
            .iter()
            .find(|n| n.name == "body" && n.attrs.get("name").is_none_or(|v| v == "main"))
        {
            doc.blocks = blocks(body, true, &notes);
        }
        for (id, (media_type, bytes)) in binaries {
            let digest = ContentDigest(Sha256::digest(&bytes).into());
            doc.media
                .insert(MediaAsset {
                    logical_paths: vec![id.clone()],
                    digest,
                    media_type,
                    bytes: Arc::from(bytes),
                })
                .map_err(|e| FormatError::new("fb2", e.to_string()))?;
            doc.media_references.push(MediaReference {
                logical_path: id,
                digest,
            });
        }
        Ok(doc)
    }
}

fn parse(source: &[u8], limits: folio_core::model::ValidationLimits) -> Result<Element, String> {
    let mut reader = XmlReader::from_reader(source);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Element> = Vec::new();
    let mut root = None;
    let mut buf = Vec::new();
    let mut nodes = 0usize;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(start)) => {
                nodes += 1;
                if nodes > limits.max_nodes || stack.len() + 1 > limits.max_depth {
                    return Err("FB2 XML structure exceeds conversion limits".into());
                }
                let xml_name = String::from_utf8_lossy(start.name().as_ref()).into_owned();
                let name = local(start.name().as_ref());
                let mut el = Element {
                    name,
                    xml_name,
                    ..Element::default()
                };
                for a in start.attributes().with_checks(false) {
                    let a = a.map_err(|e| e.to_string())?;
                    el.attrs.insert(
                        local(a.key.as_ref()),
                        a.decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )
                        .map_err(|e| e.to_string())?
                        .into_owned(),
                    );
                }
                stack.push(el);
            }
            Ok(Event::Empty(start)) => {
                nodes += 1;
                if nodes > limits.max_nodes || stack.len() + 1 > limits.max_depth {
                    return Err("FB2 XML structure exceeds conversion limits".into());
                }
                let xml_name = String::from_utf8_lossy(start.name().as_ref()).into_owned();
                let name = local(start.name().as_ref());
                let mut el = Element {
                    name,
                    xml_name,
                    ..Element::default()
                };
                for a in start.attributes().with_checks(false) {
                    let a = a.map_err(|e| e.to_string())?;
                    el.attrs.insert(
                        local(a.key.as_ref()),
                        a.decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )
                        .map_err(|e| e.to_string())?
                        .into_owned(),
                    );
                }
                append(&mut stack, &mut root, el)?;
            }
            Ok(Event::Text(t)) => {
                if let Some(el) = stack.last_mut() {
                    let raw = t
                        .xml_content(quick_xml::XmlVersion::Implicit1_0)
                        .map_err(|e| e.to_string())?;
                    let value = quick_xml::escape::unescape(&raw)
                        .map_err(|e| e.to_string())?
                        .into_owned();
                    el.text.push_str(&value);
                    el.content.push(Content::Text(value));
                }
            }
            Ok(Event::CData(t)) => {
                if let Some(el) = stack.last_mut() {
                    let value = String::from_utf8_lossy(t.as_ref()).into_owned();
                    el.text.push_str(&value);
                    el.content.push(Content::Text(value));
                }
            }
            Ok(Event::GeneralRef(reference)) => {
                if let Some(el) = stack.last_mut() {
                    let value = if let Some(character) = reference
                        .resolve_char_ref()
                        .map_err(|error| error.to_string())?
                    {
                        character.to_string()
                    } else {
                        let name = reference.decode().map_err(|error| error.to_string())?;
                        quick_xml::escape::resolve_predefined_entity(&name)
                            .ok_or_else(|| format!("unknown XML entity: &{name};"))?
                            .to_owned()
                    };
                    el.text.push_str(&value);
                    el.content.push(Content::Text(value));
                }
            }
            Ok(Event::End(end)) => {
                let el = stack.last().ok_or("unexpected closing element")?;
                if end.name().as_ref() != el.xml_name.as_bytes() {
                    return Err("invalid XML: mismatched closing element".into());
                }
                let el = stack.pop().expect("checked non-empty stack");
                append(&mut stack, &mut root, el)?;
            }
            Ok(Event::Eof) => break,
            Ok(Event::Decl(_) | Event::Comment(_) | Event::PI(_) | Event::DocType(_)) => {}
            Err(e) => return Err(format!("invalid XML: {e}")),
        }
        buf.clear();
    }
    if !stack.is_empty() {
        return Err("invalid XML: unclosed element".into());
    }
    root.ok_or_else(|| "invalid XML: missing root element".into())
}
fn append(stack: &mut [Element], root: &mut Option<Element>, el: Element) -> Result<(), String> {
    if let Some(parent) = stack.last_mut() {
        parent.content.push(Content::Child(el.clone()));
        parent.children.push(el);
    } else if root.is_some() {
        return Err("invalid XML: multiple root elements".into());
    } else {
        *root = Some(el);
    }
    Ok(())
}
fn local(n: &[u8]) -> String {
    let n = String::from_utf8_lossy(n);
    n.rsplit(':').next().unwrap_or(&n).to_owned()
}
fn child<'a>(e: &'a Element, name: &str) -> Option<&'a Element> {
    e.children.iter().find(|c| c.name == name)
}
fn raw_text(e: &Element) -> String {
    let mut s = String::new();
    for c in &e.content {
        match c {
            Content::Text(t) => s.push_str(t),
            Content::Child(c) => s.push_str(&raw_text(c)),
        }
    }
    s
}
fn text(e: &Element) -> String {
    raw_text(e).split_whitespace().collect::<Vec<_>>().join(" ")
}
fn note_sections(body: &Element) -> BTreeMap<String, Vec<Block>> {
    body.children
        .iter()
        .filter(|n| n.name == "section")
        .filter_map(|section| {
            let id = section.attrs.get("id")?.clone();
            let mut content = section.clone();
            content.children.retain(|c| c.name != "title");
            content
                .content
                .retain(|c| !matches!(c,Content::Child(x) if x.name=="title"));
            Some((id, blocks(&content, false, &BTreeMap::new())))
        })
        .collect()
}
fn metadata(title: &Element, out: &mut BTreeMap<String, MetaValue>) {
    let authors = title
        .children
        .iter()
        .filter(|x| x.name == "author")
        .map(|a| {
            let name = ["first-name", "middle-name", "last-name", "nickname"]
                .iter()
                .filter_map(|n| child(a, n).map(text))
                .collect::<Vec<_>>()
                .join(" ");
            MetaValue::Inlines(words(&name))
        })
        .collect::<Vec<_>>();
    if !authors.is_empty() {
        out.insert("author".into(), MetaValue::List(authors));
    }
    if let Some(e) = child(title, "book-title") {
        out.insert("title".into(), MetaValue::Inlines(words(&text(e))));
    }
    if let Some(e) = child(title, "date") {
        out.insert("date".into(), MetaValue::Inlines(words(&text(e))));
    }
    if let Some(e) = child(title, "annotation") {
        out.insert(
            "abstract".into(),
            MetaValue::Blocks(blocks(e, false, &BTreeMap::new())),
        );
    }
    if let Some(image) = child(title, "coverpage")
        .and_then(|x| child(x, "image"))
        .and_then(|x| x.attrs.get("href"))
    {
        out.insert(
            "cover-image".into(),
            MetaValue::String(image.trim_start_matches('#').into()),
        );
    }
}
fn words(s: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    for (i, w) in s.split_whitespace().enumerate() {
        if i > 0 {
            out.push(Inline::Space);
        }
        out.push(Inline::Str(w.into()));
    }
    out
}
fn blocks(e: &Element, section_mode: bool, notes: &BTreeMap<String, Vec<Block>>) -> Vec<Block> {
    let mut out = Vec::new();
    for c in &e.children {
        match c.name.as_str() {
            "section" => {
                let inner = blocks(c, false, notes);
                let id = c.attrs.get("id").cloned().unwrap_or_default();
                out.push(Block::Div(
                    Attr {
                        identifier: id,
                        classes: vec!["section".into()],
                        key_values: vec![],
                    },
                    inner,
                ));
            }
            "title" => {
                let xs = words(&text(c));
                out.push(Block::Header(
                    if section_mode { 1 } else { 2 },
                    Attr::empty(),
                    xs,
                ));
            }
            "p" => out.push(Block::Para(inlines(c, notes))),
            "epigraph" => out.push(Block::Div(
                Attr {
                    identifier: String::new(),
                    classes: vec!["epigraph".into()],
                    key_values: vec![],
                },
                blocks(c, false, notes),
            )),
            "poem" | "cite" => out.extend(blocks(c, false, notes)),
            _ => {}
        }
    }
    out
}
fn inlines(e: &Element, notes: &BTreeMap<String, Vec<Block>>) -> Vec<Inline> {
    let mut out = Vec::new();
    for item in &e.content {
        let c = match item {
            Content::Text(t) => {
                append_text(&mut out, t);
                continue;
            }
            Content::Child(c) => c,
        };
        let xs = inlines(c, notes);
        let inner = if xs.is_empty() { words(&text(c)) } else { xs };
        match c.name.as_str() {
            "emphasis" => out.push(Inline::Emph(inner)),
            "strong" => out.push(Inline::Strong(inner)),
            "strikethrough" => out.push(Inline::Strikeout(inner)),
            "a" => {
                let href = c.attrs.get("href").cloned().unwrap_or_default();
                if c.attrs.get("type").is_some_and(|v| v == "note") {
                    if let Some(note) = notes.get(href.trim_start_matches('#')) {
                        out.push(Inline::Note(note.clone()));
                    } else {
                        out.push(Inline::Link(
                            Attr::empty(),
                            inner,
                            Target {
                                url: href,
                                title: String::new(),
                            },
                        ));
                    }
                } else {
                    out.push(Inline::Link(
                        Attr::empty(),
                        inner,
                        Target {
                            url: href,
                            title: String::new(),
                        },
                    ));
                }
            }
            "image" => out.push(Inline::Image(
                Attr::empty(),
                c.attrs.get("alt").map(|x| words(x)).unwrap_or_default(),
                Target {
                    url: c
                        .attrs
                        .get("href")
                        .map(|x| x.trim_start_matches('#').to_owned())
                        .unwrap_or_default(),
                    title: String::new(),
                },
            )),
            "sub" => out.push(Inline::Subscript(inner)),
            "sup" => out.push(Inline::Superscript(inner)),
            "code" => out.push(Inline::Code(Attr::empty(), raw_text(c))),
            _ => out.extend(inner),
        }
    }
    if matches!(out.last(), Some(Inline::Space)) {
        out.pop();
    }
    out
}
fn append_text(out: &mut Vec<Inline>, s: &str) {
    if s.trim().is_empty() {
        if !out.is_empty() && !matches!(out.last(), Some(Inline::Space)) {
            out.push(Inline::Space);
        }
        return;
    }
    let leading = s.chars().next().is_some_and(char::is_whitespace);
    let trailing = s.chars().last().is_some_and(char::is_whitespace);
    if leading && !out.is_empty() && !matches!(out.last(), Some(Inline::Space)) {
        out.push(Inline::Space);
    }
    out.extend(words(s));
    if trailing && !matches!(out.last(), Some(Inline::Space)) {
        out.push(Inline::Space);
    }
}
fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let compact: Vec<u8> = input
        .bytes()
        .filter(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
        .collect();
    STANDARD.decode(compact).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;
    use crate::registry::FormatOptions;
    use folio_core::resource::{ConversionContext, ResourceOptions};
    use serde_json::Value;

    fn read_fixture(name: &str) -> Result<Document, FormatError> {
        let bytes = std::fs::read(format!("../../tests/fixtures/fb2/{name}.fb2")).unwrap();
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: std::path::PathBuf::from("."),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        Fb2Reader.read(&bytes, &FormatOptions::default(), &mut context)
    }

    #[test]
    fn reader_matches_pandoc_oracle_fixtures() {
        for name in ["reader-comprehensive", "reader-minimal", "reader-empty"] {
            let document = read_fixture(name).unwrap();
            let actual: Value = serde_json::from_slice(&json::encode(&document).unwrap()).unwrap();
            let expected: Value = serde_json::from_slice(
                &std::fs::read(format!("../../tests/fixtures/fb2/oracle/{name}.json")).unwrap(),
            )
            .unwrap();
            assert_eq!(actual, expected, "oracle mismatch for {name}");
        }
    }

    #[test]
    fn reader_enforces_input_and_embedded_media_quotas() {
        let options = FormatOptions::default();
        let input_quotas = folio_core::resource::ResourceQuotas {
            max_resource_bytes: 1,
            ..Default::default()
        };
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: std::path::PathBuf::from("."),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: input_quotas,
            source: None,
        })
        .unwrap();
        assert!(
            Fb2Reader
                .read(b"<FictionBook/>", &options, &mut context)
                .is_err()
        );

        let media_quotas = folio_core::resource::ResourceQuotas {
            max_total_bytes: 1,
            ..Default::default()
        };
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: std::path::PathBuf::from("."),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: media_quotas,
            source: None,
        })
        .unwrap();
        assert!(
            Fb2Reader
                .read(
                    b"<FictionBook><binary id=\"cover\">AQI=</binary></FictionBook>",
                    &options,
                    &mut context,
                )
                .is_err()
        );
    }

    #[test]
    fn parser_rejects_mismatched_nesting_and_enforces_structure_quotas() {
        let limits = folio_core::model::ValidationLimits {
            max_nodes: 2,
            max_depth: 2,
        };
        assert!(parse(b"<FictionBook><body></FictionBook></body>", limits).is_err());
        assert!(parse(b"<a><b><c/></b></a>", limits).is_err());
        assert!(parse(b"<a><b/><c/></a>", limits).is_err());
    }

    #[test]
    fn parser_requires_exactly_one_root_element() {
        let limits = folio_core::model::ValidationLimits {
            max_nodes: 10,
            max_depth: 10,
        };
        let root = parse(b"<FictionBook/>", limits).unwrap();
        assert_eq!(root.name, "FictionBook");
        assert!(root.children.is_empty());
        assert!(parse(b"<Other/><FictionBook/>", limits).is_err());
        assert!(parse(b"<FictionBook/><Other/>", limits).is_err());
    }

    #[test]
    fn parser_preserves_predefined_and_numeric_xml_references() {
        let root = parse(
            b"<FictionBook><body><p>A &amp; B &#x41; &#65;</p></body></FictionBook>",
            folio_core::model::ValidationLimits {
                max_nodes: 10,
                max_depth: 10,
            },
        )
        .unwrap();
        let paragraph = &root.children[0].children[0];
        assert_eq!(text(paragraph), "A & B A A");
    }

    #[test]
    fn base64_decoder_rejects_invalid_or_partial_encodings() {
        assert_eq!(decode_base64("iVBORw=="), Some(vec![137, 80, 78, 71]));
        assert_eq!(decode_base64("iV\nBO\tRw=="), Some(vec![137, 80, 78, 71]));
        for invalid in [
            "iVBORw==garbage",
            "iVBORw",
            "iVBORw=",
            "iVBORw==!",
            "-___",
            "iVBORw==\u{000b}",
        ] {
            assert!(decode_base64(invalid).is_none(), "accepted {invalid:?}");
        }
    }

    #[test]
    fn truncated_fb2_is_rejected_and_embedded_resource_is_deduplicated() {
        assert!(read_fixture("reader-truncated").is_err());
        let document = read_fixture("reader-comprehensive").unwrap();
        let asset = document
            .media
            .get(&document.media_references[0].digest)
            .unwrap();
        assert_eq!(asset.logical_paths, vec!["cover-image"]);
        assert_eq!(
            asset.bytes.as_ref(),
            &[
                137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0,
                1, 8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 252,
                255, 31, 0, 3, 3, 2, 0, 239, 191, 164, 191, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
                96, 130
            ]
        );
    }
}
