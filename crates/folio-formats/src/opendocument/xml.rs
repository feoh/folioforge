//! Bounded, namespace-aware XML tree used by the OpenDocument readers.
use quick_xml::{
    Reader as XmlReader, XmlVersion,
    encoding::Decoder,
    escape::resolve_xml_entity,
    events::{BytesStart, Event},
};
use std::collections::HashMap;

const MAX_XML_BYTES: usize = 32 * 1024 * 1024;
const MAX_NODES: usize = 1_000_000;
const MAX_DEPTH: usize = 512;

/// Namespaces the reader distinguishes; everything else is `Other`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Ns {
    Office,
    Text,
    Table,
    Draw,
    Fo,
    Style,
    Svg,
    Xlink,
    Math,
    Manifest,
    #[default]
    Other,
}

impl Ns {
    fn from_uri(uri: &str) -> Self {
        match uri {
            "urn:oasis:names:tc:opendocument:xmlns:office:1.0" => Self::Office,
            "urn:oasis:names:tc:opendocument:xmlns:text:1.0" => Self::Text,
            "urn:oasis:names:tc:opendocument:xmlns:table:1.0" => Self::Table,
            "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" => Self::Draw,
            "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" => Self::Fo,
            "urn:oasis:names:tc:opendocument:xmlns:style:1.0" => Self::Style,
            "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" => Self::Svg,
            "http://www.w3.org/1999/xlink" => Self::Xlink,
            "http://www.w3.org/1998/Math/MathML" => Self::Math,
            "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" => Self::Manifest,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum Content {
    Text(String),
    Element(Node),
}

#[derive(Clone, Debug, Default)]
pub(super) struct Node {
    pub ns: Ns,
    pub name: String,
    attrs: Vec<(Ns, String, String)>,
    pub content: Vec<Content>,
}

impl Node {
    pub fn is(&self, ns: Ns, name: &str) -> bool {
        self.ns == ns && self.name == name
    }

    pub fn attr(&self, ns: Ns, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(attr_ns, attr_name, _)| *attr_ns == ns && attr_name == name)
            .map(|(_, _, value)| value.as_str())
    }

    pub fn attributes(&self) -> impl Iterator<Item = (&str, &str)> {
        self.attrs
            .iter()
            .map(|(_, name, value)| (name.as_str(), value.as_str()))
    }

    pub fn set_attr(&mut self, ns: Ns, name: &str, value: String) {
        self.attrs
            .retain(|(attr_ns, attr_name, _)| *attr_ns != ns || attr_name != name);
        self.attrs.push((ns, name.to_owned(), value));
    }

    pub fn elements(&self) -> impl Iterator<Item = &Node> {
        self.content.iter().filter_map(|part| match part {
            Content::Element(node) => Some(node),
            Content::Text(_) => None,
        })
    }

    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Node> {
        self.content.iter_mut().filter_map(|part| match part {
            Content::Element(node) => Some(node),
            Content::Text(_) => None,
        })
    }

    pub fn child(&self, ns: Ns, name: &str) -> Option<&Node> {
        self.elements().find(|node| node.is(ns, name))
    }

    pub fn child_mut(&mut self, ns: Ns, name: &str) -> Option<&mut Node> {
        self.elements_mut().find(|node| node.is(ns, name))
    }

    pub fn children_named<'a>(
        &'a self,
        ns: Ns,
        name: &'a str,
    ) -> impl Iterator<Item = &'a Node> + 'a {
        self.elements().filter(move |node| node.is(ns, name))
    }

    /// Character data of this element and its descendants, in order.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for part in &self.content {
            match part {
                Content::Text(value) => text.push_str(value),
                Content::Element(node) => text.push_str(&node.text()),
            }
        }
        text
    }

    fn push_text(&mut self, text: &str) {
        if let Some(Content::Text(last)) = self.content.last_mut() {
            last.push_str(text);
        } else {
            self.content.push(Content::Text(text.to_owned()));
        }
    }
}

type Scope = HashMap<String, Ns>;

fn element(
    start: &BytesStart<'_>,
    decoder: Decoder,
    scope: &mut Scope,
) -> Result<Node, String> {
    let mut attributes = Vec::new();
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|error| error.to_string())?;
        let key = String::from_utf8_lossy(attribute.key.as_ref()).into_owned();
        let value = attribute
            .decoded_and_normalized_value(XmlVersion::Implicit1_0, decoder)
            .map_err(|error| error.to_string())?
            .into_owned();
        if key == "xmlns" {
            scope.insert(String::new(), Ns::from_uri(&value));
        } else if let Some(prefix) = key.strip_prefix("xmlns:") {
            scope.insert(prefix.to_owned(), Ns::from_uri(&value));
        } else {
            attributes.push((key, value));
        }
    }
    let resolve = |prefix: &str| scope.get(prefix).copied().unwrap_or_default();
    let attrs = attributes
        .into_iter()
        .map(|(key, value)| match key.split_once(':') {
            Some((prefix, name)) => (resolve(prefix), name.to_owned(), value),
            None => (Ns::Other, key, value),
        })
        .collect();
    let qualified = String::from_utf8_lossy(start.name().as_ref()).into_owned();
    let (prefix, name) = qualified.split_once(':').unwrap_or(("", &qualified));
    Ok(Node {
        ns: resolve(prefix),
        name: name.to_owned(),
        attrs,
        content: Vec::new(),
    })
}

/// Parse one XML document into a tree, enforcing size, node and depth limits.
pub(super) fn parse(xml: &[u8]) -> Result<Node, String> {
    if xml.len() > MAX_XML_BYTES {
        return Err("OpenDocument XML exceeds 32 MiB".into());
    }
    let mut reader = XmlReader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut stack = vec![Node::default()];
    let mut scopes = vec![Scope::new()];
    let mut nodes = 0usize;
    loop {
        let event = reader.read_event().map_err(|error| error.to_string())?;
        let parent = stack.last_mut().ok_or("unexpected closing tag")?;
        match event {
            Event::Start(start) | Event::Empty(start)
                if {
                    nodes += 1;
                    nodes > MAX_NODES
                } =>
            {
                drop(start);
                return Err("OpenDocument XML node limit exceeded".into());
            }
            Event::Start(start) => {
                if stack.len() >= MAX_DEPTH {
                    return Err("OpenDocument XML nesting exceeds 512 elements".into());
                }
                let mut scope = scopes.last().cloned().unwrap_or_default();
                stack.push(element(&start, reader.decoder(), &mut scope)?);
                scopes.push(scope);
            }
            Event::Empty(start) => {
                let mut scope = scopes.last().cloned().unwrap_or_default();
                let node = element(&start, reader.decoder(), &mut scope)?;
                parent.content.push(Content::Element(node));
            }
            Event::End(_) => {
                if stack.len() < 2 {
                    return Err("unexpected closing tag".into());
                }
                scopes.pop();
                if let (Some(node), Some(parent)) = (stack.pop(), stack.last_mut()) {
                    parent.content.push(Content::Element(node));
                }
            }
            Event::Text(text) => {
                parent.push_text(&text.decode().map_err(|error| error.to_string())?);
            }
            Event::CData(text) => {
                parent.push_text(&text.decode().map_err(|error| error.to_string())?);
            }
            Event::GeneralRef(reference) => {
                let character = reference
                    .resolve_char_ref()
                    .map_err(|error| error.to_string())?;
                if let Some(character) = character {
                    parent.push_text(character.encode_utf8(&mut [0; 4]));
                } else {
                    let name = reference.decode().map_err(|error| error.to_string())?;
                    let value = resolve_xml_entity(&name)
                        .ok_or_else(|| format!("undefined XML entity {name:?}"))?;
                    parent.push_text(value);
                }
            }
            Event::DocType(_) => return Err("DOCTYPE is not allowed".into()),
            Event::Eof => break,
            Event::Comment(_) | Event::PI(_) | Event::Decl(_) => {}
        }
    }
    if stack.len() != 1 {
        return Err("unclosed XML element".into());
    }
    let mut roots = stack
        .swap_remove(0)
        .content
        .into_iter()
        .filter_map(|part| match part {
            Content::Element(node) => Some(node),
            Content::Text(_) => None,
        });
    match (roots.next(), roots.next()) {
        (Some(root), None) => Ok(root),
        _ => Err("XML must contain exactly one document root".into()),
    }
}
