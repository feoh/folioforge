//! A bounded element tree for package parts, with prefixes normalized by
//! namespace so that lookups do not depend on the names an author chose.
use quick_xml::{
    NsReader, XmlVersion,
    events::{BytesStart, Event},
    name::ResolveResult,
};

#[derive(Debug, Default)]
pub(super) struct Element {
    /// `prefix:local` with the conventional prefix of the namespace.
    pub(super) name: String,
    pub(super) attributes: Vec<(String, String)>,
    pub(super) children: Vec<Node>,
}

#[derive(Debug)]
pub(super) enum Node {
    Element(Element),
    Text(String),
}

impl Element {
    pub(super) fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find_map(|(key, value)| (key == name).then_some(value.as_str()))
    }

    pub(super) fn elements(&self) -> impl DoubleEndedIterator<Item = &Element> {
        self.children.iter().filter_map(|child| match child {
            Node::Element(element) => Some(element),
            Node::Text(_) => None,
        })
    }

    pub(super) fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|element| element.name == name)
    }

    pub(super) fn path(&self, names: &[&str]) -> Option<&Element> {
        names
            .iter()
            .try_fold(self, |element, name| element.child(name))
    }

    /// The `w:val` of a direct child, the usual shape of a Word property.
    pub(super) fn child_val(&self, name: &str) -> Option<&str> {
        self.child(name)?.attr("w:val")
    }

    pub(super) fn text(&self) -> String {
        let mut text = String::new();
        for child in &self.children {
            match child {
                Node::Text(value) => text.push_str(value),
                Node::Element(element) => text.push_str(&element.text()),
            }
        }
        text
    }

    /// The first element with this name in document order, itself included.
    pub(super) fn descendant(&self, name: &str) -> Option<&Element> {
        if self.name == name {
            return Some(self);
        }
        self.elements().find_map(|child| child.descendant(name))
    }
}

fn canonical_prefix(namespace: &[u8]) -> Option<&'static str> {
    Some(match namespace {
        b"http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        | b"http://purl.oclc.org/ooxml/wordprocessingml/main" => "w",
        b"http://schemas.openxmlformats.org/officeDocument/2006/relationships"
        | b"http://purl.oclc.org/ooxml/officeDocument/relationships" => "r",
        b"http://schemas.openxmlformats.org/officeDocument/2006/math"
        | b"http://purl.oclc.org/ooxml/officeDocument/math" => "m",
        b"http://schemas.openxmlformats.org/drawingml/2006/main"
        | b"http://purl.oclc.org/ooxml/drawingml/main" => "a",
        b"http://schemas.openxmlformats.org/drawingml/2006/picture"
        | b"http://purl.oclc.org/ooxml/drawingml/picture" => "pic",
        b"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
        | b"http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing" => "wp",
        b"http://schemas.openxmlformats.org/drawingml/2006/chart"
        | b"http://purl.oclc.org/ooxml/drawingml/chart" => "c",
        b"http://schemas.openxmlformats.org/drawingml/2006/diagram"
        | b"http://purl.oclc.org/ooxml/drawingml/diagram" => "dgm",
        b"http://schemas.openxmlformats.org/markup-compatibility/2006" => "mc",
        b"http://schemas.microsoft.com/office/drawing/2016/SVG/main" => "asvg",
        b"http://schemas.microsoft.com/office/word/2010/wordml" => "w14",
        b"urn:schemas-microsoft-com:vml" => "v",
        b"urn:schemas-microsoft-com:office:office" => "o",
        b"http://www.w3.org/XML/1998/namespace" => "xml",
        _ => return None,
    })
}

fn qualified(namespace: &ResolveResult<'_>, name: &[u8], local: &[u8]) -> String {
    let local = String::from_utf8_lossy(local);
    match namespace {
        ResolveResult::Bound(uri) => match canonical_prefix(uri.as_ref()) {
            Some(prefix) => format!("{prefix}:{local}"),
            None => format!("?:{local}"),
        },
        ResolveResult::Unbound => local.into_owned(),
        ResolveResult::Unknown(_) => String::from_utf8_lossy(name).into_owned(),
    }
}

fn read_element(reader: &NsReader<&[u8]>, start: &BytesStart<'_>) -> Result<Element, String> {
    let (namespace, local) = reader.resolver().resolve_element(start.name());
    let mut element = Element {
        name: qualified(&namespace, start.name().as_ref(), local.as_ref()),
        ..Element::default()
    };
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|error| error.to_string())?;
        if attribute.key.as_namespace_binding().is_some() {
            continue;
        }
        let (namespace, local) = reader.resolver().resolve_attribute(attribute.key);
        let value = attribute
            .decoded_and_normalized_value(XmlVersion::Implicit1_0, reader.decoder())
            .map_err(|error| error.to_string())?
            .into_owned();
        element.attributes.push((
            qualified(&namespace, attribute.key.as_ref(), local.as_ref()),
            value,
        ));
    }
    Ok(element)
}

fn append_text(parent: Option<&mut Element>, text: &str) -> Result<(), String> {
    let Some(parent) = parent else {
        return if text.trim().is_empty() {
            Ok(())
        } else {
            Err("text outside the XML root element".into())
        };
    };
    if let Some(Node::Text(previous)) = parent.children.last_mut() {
        previous.push_str(text);
    } else {
        parent.children.push(Node::Text(text.to_owned()));
    }
    Ok(())
}

/// Parse a package part. Document type declarations are refused, so an entity
/// can only be one that XML predefines.
pub(super) fn parse(source: &[u8], max_depth: usize) -> Result<Element, String> {
    let source = source.strip_prefix(b"\xef\xbb\xbf").unwrap_or(source);
    let mut reader = NsReader::from_reader(source);
    let mut stack: Vec<Element> = Vec::new();
    let mut root = None;
    loop {
        match reader.read_event().map_err(|error| error.to_string())? {
            Event::Start(start) => {
                if root.is_some() {
                    return Err("multiple XML root elements".into());
                }
                if stack.len() >= max_depth {
                    return Err("XML depth limit exceeded".into());
                }
                stack.push(read_element(&reader, &start)?);
            }
            Event::Empty(start) => {
                if stack.len() >= max_depth {
                    return Err("XML depth limit exceeded".into());
                }
                let element = read_element(&reader, &start)?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(Node::Element(element)),
                    None if root.is_none() => root = Some(element),
                    None => return Err("multiple XML root elements".into()),
                }
            }
            Event::End(_) => {
                let element = stack.pop().ok_or("unexpected closing XML element")?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(Node::Element(element)),
                    None => root = Some(element),
                }
            }
            Event::Text(text) => {
                let text = text.xml10_content().map_err(|error| error.to_string())?;
                append_text(stack.last_mut(), &text)?;
            }
            Event::CData(text) => {
                let text = text.decode().map_err(|error| error.to_string())?;
                append_text(stack.last_mut(), &text)?;
            }
            Event::GeneralRef(reference) => {
                let character = reference
                    .resolve_char_ref()
                    .map_err(|error| error.to_string())?;
                let text = match character {
                    Some(character) => character.to_string(),
                    None => {
                        let name = reference.decode().map_err(|error| error.to_string())?;
                        quick_xml::escape::resolve_predefined_entity(&name)
                            .ok_or_else(|| format!("unknown XML entity &{name};"))?
                            .to_owned()
                    }
                };
                append_text(stack.last_mut(), &text)?;
            }
            Event::DocType(_) => {
                return Err("DOCTYPE declarations are not accepted".into());
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err("unclosed XML element".into());
    }
    root.ok_or_else(|| "missing XML root element".into())
}

/// Escape character data or an attribute value, dropping what XML 1.0 forbids.
pub(super) fn escape_into(text: &str, output: &mut String) {
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\u{0}'..='\u{8}'
            | '\u{b}'
            | '\u{c}'
            | '\u{e}'..='\u{1f}'
            | '\u{fffe}'
            | '\u{ffff}' => {}
            _ => output.push(character),
        }
    }
}

pub(super) fn escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    escape_into(text, &mut output);
    output
}
