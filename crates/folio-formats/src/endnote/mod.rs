//! EndNote XML bibliography reader.
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Citation, CitationMode, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;
use quick_xml::Reader as XmlReader;
use quick_xml::events::Event;
use std::collections::BTreeMap;

const FORMAT: &str = "endnotexml";

pub struct EndNoteXmlReader;

impl Reader for EndNoteXmlReader {
    fn supports_extension(&self, name: &str) -> bool {
        name.eq_ignore_ascii_case("xml")
    }

    fn read(
        &self,
        source: &[u8],
        _: &FormatOptions,
        _: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        read(source)
    }
}

#[derive(Clone, Debug, Default)]
struct Node {
    name: String,
    qualified_name: String,
    text: String,
    children: Vec<Node>,
    content: Vec<Content>,
    attrs: BTreeMap<String, String>,
}
#[derive(Clone, Debug)]
enum Content {
    Text(String),
    Child(usize),
}

/// Parse EndNote XML into Pandoc-compatible citation metadata.
pub fn read(source: &[u8]) -> Result<Document, FormatError> {
    let mut reader = XmlReader::from_reader(source);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = false;
    let mut stack = vec![Node::default()];
    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                let mut node = Node {
                    name: String::from_utf8_lossy(event.local_name().as_ref()).into_owned(),
                    qualified_name: String::from_utf8_lossy(event.name().as_ref()).into_owned(),
                    ..Node::default()
                };
                for attr in event.attributes().with_checks(true) {
                    let attr = attr.map_err(|e| {
                        FormatError::new(FORMAT, format!("invalid XML attribute: {e}"))
                    })?;
                    let key = String::from_utf8_lossy(attr.key.local_name().as_ref()).into_owned();
                    let value = attr
                        .decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )
                        .map_err(|e| {
                            FormatError::new(FORMAT, format!("invalid XML attribute value: {e}"))
                        })?;
                    node.attrs.insert(key, value.into_owned());
                }
                stack.push(node);
            }
            Ok(Event::Empty(event)) => {
                let mut node = Node {
                    name: String::from_utf8_lossy(event.local_name().as_ref()).into_owned(),
                    qualified_name: String::from_utf8_lossy(event.name().as_ref()).into_owned(),
                    ..Node::default()
                };
                for attr in event.attributes().with_checks(true) {
                    let attr = attr.map_err(|e| {
                        FormatError::new(FORMAT, format!("invalid XML attribute: {e}"))
                    })?;
                    node.attrs.insert(
                        String::from_utf8_lossy(attr.key.local_name().as_ref()).into_owned(),
                        attr.decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )
                        .map_err(|e| {
                            FormatError::new(FORMAT, format!("invalid XML attribute value: {e}"))
                        })?
                        .into_owned(),
                    );
                }
                let parent = stack.last_mut().expect("root node");
                parent.children.push(node);
                parent
                    .content
                    .push(Content::Child(parent.children.len() - 1));
            }
            Ok(Event::Text(text)) => {
                let text = text
                    .decode()
                    .map_err(|e| FormatError::new(FORMAT, format!("invalid XML text: {e}")))?;
                let parent = stack.last_mut().expect("root node");
                parent.text.push_str(&text);
                parent.content.push(Content::Text(text.into_owned()));
            }
            Ok(Event::CData(text)) => {
                let text = String::from_utf8_lossy(&text).into_owned();
                let parent = stack.last_mut().expect("root node");
                parent.text.push_str(&text);
                parent.content.push(Content::Text(text));
            }
            Ok(Event::GeneralRef(reference)) => {
                let value = reference
                    .resolve_char_ref()
                    .map_err(|e| FormatError::new(FORMAT, format!("invalid XML reference: {e}")))?
                    .map(|c| c.to_string())
                    .or_else(|| match &*reference {
                        b"amp" => Some("&".into()),
                        b"lt" => Some("<".into()),
                        b"gt" => Some(">".into()),
                        b"apos" => Some("'".into()),
                        b"quot" => Some("\"".into()),
                        _ => None,
                    })
                    .ok_or_else(|| FormatError::new(FORMAT, "unknown XML entity"))?;
                let parent = stack.last_mut().expect("root node");
                parent.text.push_str(&value);
                parent.content.push(Content::Text(value));
            }
            Ok(Event::End(event)) => {
                if stack.len() == 1 {
                    return Err(FormatError::new(FORMAT, "unexpected closing XML tag"));
                }
                let closing_name = String::from_utf8_lossy(event.name().as_ref()).into_owned();
                if stack.last().expect("non-root node").qualified_name != closing_name {
                    return Err(FormatError::new(
                        FORMAT,
                        format!("mismatched XML closing tag: {closing_name}"),
                    ));
                }
                let node = stack.pop().expect("non-root node");
                let parent = stack.last_mut().expect("root node");
                parent.children.push(node);
                parent
                    .content
                    .push(Content::Child(parent.children.len() - 1));
            }
            Ok(Event::Eof) => break,
            Ok(Event::Decl(_) | Event::Comment(_) | Event::PI(_) | Event::DocType(_)) => {}
            Err(error) => return Err(FormatError::new(FORMAT, format!("invalid XML: {error}"))),
        }
    }
    if stack.len() != 1 {
        return Err(FormatError::new(FORMAT, "truncated XML document"));
    }
    let root = stack.pop().expect("root node");
    if root.children.is_empty() {
        return Err(FormatError::new(FORMAT, "XML document has no root element"));
    }
    let records = descendants_named(&root, "record");
    let mut refs = Vec::new();
    for (index, record) in records.iter().enumerate() {
        refs.push(reference(record, index));
    }
    let mut document = Document::empty();
    document.api_version = vec![1, 23, 1, 2];
    document.metadata.insert(
        "nocite".into(),
        MetaValue::Inlines(vec![Inline::Cite(
            vec![Citation {
                id: "*".into(),
                mode: CitationMode::NormalCitation,
                prefix: Vec::new(),
                suffix: Vec::new(),
                note_number: 0,
                hash: 0,
            }],
            vec![Inline::Str("[@*]".into())],
        )]),
    );
    document
        .metadata
        .insert("references".into(), MetaValue::List(refs));
    Ok(document)
}

fn descendants_named<'a>(node: &'a Node, name: &str) -> Vec<&'a Node> {
    let mut found = Vec::new();
    for child in &node.children {
        if child.name == name {
            found.push(child);
        } else {
            found.extend(descendants_named(child, name));
        }
    }
    found
}
fn child<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    node.children.iter().find(|n| n.name == name)
}
fn nested_text(node: &Node) -> String {
    let mut text = String::new();
    for item in &node.content {
        match item {
            Content::Text(value) => text.push_str(value),
            Content::Child(index) => text.push_str(&nested_text(&node.children[*index])),
        }
    }
    text
}
fn value(record: &Node, parent: &str, key: &str) -> Option<String> {
    child(record, parent)
        .and_then(|p| child(p, key))
        .map(nested_text)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}
fn reference(record: &Node, _index: usize) -> MetaValue {
    let mut fields = BTreeMap::new();
    let ref_type = child(record, "ref-type");
    let type_id = ref_type
        .map(|n| nested_text(n).trim().to_owned())
        .unwrap_or_default();
    let type_name = ref_type
        .and_then(|n| n.attrs.get("name"))
        .map(String::as_str)
        .unwrap_or("");
    fields.insert(
        "type".into(),
        MetaValue::String(reference_type(&type_id, type_name).into()),
    );
    let id = child(record, "rec-number")
        .map(nested_text)
        .map(|v| v.trim().to_owned())
        .unwrap_or_default();
    fields.insert("id".into(), MetaValue::String(id));
    for (xml_parent, xml_key, csl_key) in [
        ("titles", "title", "title"),
        ("titles", "secondary-title", "container-title"),
        ("titles", "tertiary-title", "collection-title"),
        ("dates", "year", "issued"),
        ("", "volume", "volume"),
        ("", "number", "number"),
        ("", "pages", "pages"),
        ("", "publisher", "publisher"),
        ("", "isbn", "ISBN"),
        ("", "electronic-resource-num", "DOI"),
        ("", "url", "URL"),
    ] {
        let found = if xml_parent.is_empty() {
            child(record, xml_key).map(nested_text)
        } else {
            value(record, xml_parent, xml_key)
        };
        if let Some(v) = found.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) {
            fields.insert(
                csl_key.into(),
                if [
                    "title",
                    "container-title",
                    "collection-title",
                    "volume",
                    "number",
                    "pages",
                ]
                .contains(&csl_key)
                {
                    inlines(&v)
                } else {
                    MetaValue::String(v)
                },
            );
        }
    }
    let mut authors = Vec::new();
    if let Some(contributors) = child(record, "contributors") {
        if let Some(authors_node) = child(contributors, "authors") {
            for author in authors_node.children.iter().filter(|n| n.name == "author") {
                let name = nested_text(author);
                let (family, given) = name
                    .split_once(',')
                    .map_or((name.trim(), ""), |(f, g)| (f.trim(), g.trim()));
                let mut person = BTreeMap::new();
                person.insert("family".into(), MetaValue::String(family.into()));
                if !given.is_empty() {
                    person.insert("given".into(), MetaValue::String(given.into()));
                }
                authors.push(MetaValue::Map(person));
            }
        }
    }
    if !authors.is_empty() {
        fields.insert("author".into(), MetaValue::List(authors));
    }
    MetaValue::Map(fields)
}
fn inlines(text: &str) -> MetaValue {
    MetaValue::Inlines(
        text.split_whitespace()
            .enumerate()
            .flat_map(|(i, word)| {
                let mut v = Vec::new();
                if i > 0 {
                    v.push(Inline::Space);
                }
                v.push(Inline::Str(word.into()));
                v
            })
            .collect(),
    )
}
fn reference_type(id: &str, name: &str) -> &'static str {
    match id.trim() {
        "1" | "17" => "article-journal",
        "2" | "6" => "book",
        "5" | "31" => "chapter",
        "10" | "21" => "paper-conference",
        "12" => "thesis",
        " report" => "report",
        _ => match name.to_ascii_lowercase().as_str() {
            "journal article" => "article-journal",
            "book" | "electronic book" => "book",
            "book section" => "chapter",
            "conference paper" => "paper-conference",
            "thesis" => "thesis",
            "report" => "report",
            _ => "article",
        },
    }
}
