//! XML parsed into a tree for the readers of XML vocabularies.
//!
//! External entities and DTDs are never loaded. Entities declared inside the
//! document are expanded within limits. DocBook input may also use the HTML
//! entity names, as in Pandoc.

use crate::texmath::MathmlNode;
use folio_core::model::{
    Alignment, Attr, Cell, Document, Inline, MediaReference, MetaValue, Row, ValidationLimits,
};
use folio_core::resource::{ConversionContext, ResolvedResource};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use std::collections::HashMap;
use std::rc::Rc;

pub(crate) const MAX_XML_BYTES: usize = folio_core::resource::MAX_INPUT_BYTES as usize;
/// Text that a document may gain from entities, or from content used twice.
const MAX_COPIED_BYTES: usize = 32 * 1024 * 1024;
/// Most entity references inside entity values.
const MAX_ENTITY_DEPTH: usize = 16;

pub(crate) const MATHML: &str = "http://www.w3.org/1998/Math/MathML";
pub(crate) const XLINK: &str = "http://www.w3.org/1999/xlink";

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Content {
    Element(Element),
    Text(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Element {
    /// Name without its prefix.
    pub(crate) name: String,
    pub(crate) prefix: String,
    /// Shared, because a document can declare a long address once and use it
    /// for every element.
    pub(crate) namespace: Rc<str>,
    /// Attributes with their names as written.
    pub(crate) attributes: Vec<(String, String)>,
    /// Positions and namespaces of the attributes that have a declared prefix.
    pub(crate) attribute_namespaces: Vec<(usize, Rc<str>)>,
    pub(crate) children: Vec<Content>,
}

impl Element {
    /// Value of an attribute, whatever its prefix.
    pub(crate) fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key.rsplit(':').next() == Some(name))
            .map(|(_, value)| value.as_str())
    }

    /// Value of an attribute that belongs to a namespace.
    pub(crate) fn attribute_in(&self, namespace: &str, name: &str) -> Option<&str> {
        self.attribute_namespaces
            .iter()
            .filter(|(_, declared)| **declared == *namespace)
            .filter_map(|(index, _)| self.attributes.get(*index))
            .find(|(key, _)| key.rsplit(':').next() == Some(name))
            .map(|(_, value)| value.as_str())
    }

    /// Value of an attribute, or an empty string.
    pub(crate) fn value(&self, name: &str) -> &str {
        self.attribute(name).unwrap_or_default()
    }

    pub(crate) fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|child| match child {
            Content::Element(element) => Some(element),
            Content::Text(_) => None,
        })
    }

    pub(crate) fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.elements().filter(move |element| element.name == name)
    }

    pub(crate) fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|element| element.name == name)
    }

    /// The first descendant with this name, in document order.
    pub(crate) fn descendant(&self, name: &str) -> Option<&Element> {
        self.elements().find_map(|element| {
            if element.name == name {
                Some(element)
            } else {
                element.descendant(name)
            }
        })
    }

    fn has_plain_name(&self, name: &str) -> bool {
        self.prefix.is_empty() && self.name == name
    }

    /// Number of elements and pieces of text, with this element.
    pub(crate) fn node_count(&self) -> usize {
        1 + self
            .children
            .iter()
            .map(|child| match child {
                Content::Element(element) => element.node_count(),
                Content::Text(_) => 1,
            })
            .sum::<usize>()
    }

    /// All character data below this element.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        self.collect_text(&mut text);
        text
    }

    fn collect_text(&self, text: &mut String) {
        for child in &self.children {
            match child {
                Content::Text(value) => text.push_str(value),
                Content::Element(element) => element.collect_text(text),
            }
        }
    }

    /// Character data directly inside this element.
    pub(crate) fn own_text(&self) -> String {
        self.children
            .iter()
            .filter_map(|child| match child {
                Content::Text(value) => Some(value.as_str()),
                Content::Element(_) => None,
            })
            .collect()
    }

    /// The element's own text as it is and its child elements as markup.
    pub(crate) fn inner_markup(&self) -> String {
        let mut markup = String::new();
        for child in &self.children {
            match child {
                Content::Text(text) => markup.push_str(text),
                Content::Element(element) => element.write_markup(&mut markup),
            }
        }
        markup
    }

    fn write_markup(&self, markup: &mut String) {
        let name = self.qualified_name();
        markup.push('<');
        markup.push_str(&name);
        for (name, value) in &self.attributes {
            let name = name.rsplit(':').next().unwrap_or(name);
            markup.push_str(&format!(" {name}=\"{}\"", crate::xml_doc::escape(value)));
        }
        if self.children.is_empty() {
            markup.push_str(" />");
            return;
        }
        markup.push('>');
        for child in &self.children {
            match child {
                Content::Text(text) => markup.push_str(&crate::xml_doc::escape(text)),
                Content::Element(element) => element.write_markup(markup),
            }
        }
        markup.push_str(&format!("</{name}>"));
    }

    pub(crate) fn qualified_name(&self) -> String {
        if self.prefix.is_empty() {
            self.name.clone()
        } else {
            format!("{}:{}", self.prefix, self.name)
        }
    }

    pub(crate) fn mathml(&self) -> MathmlNode {
        MathmlNode {
            name: self.name.clone(),
            attributes: self.attributes.clone(),
            text: self.own_text(),
            children: self.elements().map(Element::mathml).collect(),
        }
    }

    /// TeX for a MathML `math` element.
    pub(crate) fn tex(&self) -> Option<String> {
        crate::texmath::mathml_to_tex(&self.mathml()).ok()
    }
}

/// Parse a document or a sequence of elements.
pub(crate) fn parse(source: &str, limits: ValidationLimits) -> Result<Vec<Content>, String> {
    parse_with(source, limits, false)
}

/// Like [`parse`], but refuse an element with more than `max_attributes`
/// attributes and namespace declarations before the rest of them is read.
pub(crate) fn parse_with_attribute_limit(
    source: &str,
    limits: ValidationLimits,
    max_attributes: usize,
) -> Result<Vec<Content>, String> {
    parse_elements(source, limits, false, max_attributes, None)
}

/// Like [`parse`], for input that may use the HTML entity names undeclared.
pub(crate) fn parse_with_html_entities(
    source: &str,
    limits: ValidationLimits,
) -> Result<Vec<Content>, String> {
    parse_with(source, limits, true)
}

/// Parse a large document one element at a time: those at `path` below the
/// root go to `visit` and are left out of the tree that is returned. Only the
/// nodes held at one time count against the limit.
pub(crate) fn parse_streaming(
    source: &str,
    limits: ValidationLimits,
    path: &[&str],
    visit: &mut dyn FnMut(Element) -> Result<(), String>,
) -> Result<Vec<Content>, String> {
    parse_elements(
        source,
        limits,
        false,
        usize::MAX,
        Some(Stream { path, visit }),
    )
}

fn parse_with(
    source: &str,
    limits: ValidationLimits,
    html_entities: bool,
) -> Result<Vec<Content>, String> {
    parse_elements(source, limits, html_entities, usize::MAX, None)
}

fn parse_elements(
    source: &str,
    limits: ValidationLimits,
    html_entities: bool,
    max_attributes: usize,
    stream: Option<Stream<'_>>,
) -> Result<Vec<Content>, String> {
    let mut parser = Parser {
        stream,
        limits,
        html_entities,
        max_attributes,
        nodes: 0,
        expanded: 0,
        entities: HashMap::new(),
        scope: Scope::default(),
        stack: vec![(Element::default(), Vec::new())],
    };
    parser.parse(source, 0)?;
    match parser.stack.pop() {
        Some((root, _)) if parser.stack.is_empty() => Ok(root.children),
        _ => Err("missing end tag".into()),
    }
}

struct Stream<'a> {
    /// Unprefixed names from a child of the root down to the element.
    path: &'a [&'a str],
    visit: &'a mut dyn FnMut(Element) -> Result<(), String>,
}

/// Prefixes and the addresses they stand for.
type Namespaces = Vec<(String, Rc<str>)>;

/// The addresses of the prefixes that are declared at one place. A document can
/// declare very many, so each is looked up by its name.
#[derive(Default)]
struct Scope {
    /// The addresses of a prefix, the innermost last, each with the number of
    /// the element that declares it.
    addresses: HashMap<String, Vec<(usize, Rc<str>)>>,
    entered: usize,
}

impl Scope {
    fn find(&self, prefix: &str) -> Option<&Rc<str>> {
        let (_, address) = self.addresses.get(prefix)?.last()?;
        Some(address)
    }

    /// Declare the prefixes of an element. Returns those that `leave` has to
    /// take away; of two with the same name the first counts.
    fn enter(&mut self, namespaces: Namespaces) -> Vec<String> {
        self.entered += 1;
        let mut declared = Vec::with_capacity(namespaces.len());
        for (prefix, address) in namespaces {
            let addresses = self.addresses.entry(prefix.clone()).or_default();
            if addresses
                .last()
                .is_none_or(|(element, _)| *element != self.entered)
            {
                addresses.push((self.entered, address));
                declared.push(prefix);
            }
        }
        declared
    }

    fn leave(&mut self, declared: Vec<String>) {
        for prefix in declared {
            if let Some(addresses) = self.addresses.get_mut(&prefix) {
                addresses.pop();
            }
        }
    }
}

struct Parser<'a> {
    stream: Option<Stream<'a>>,
    limits: ValidationLimits,
    html_entities: bool,
    max_attributes: usize,
    nodes: usize,
    /// Bytes that came from entity values.
    expanded: usize,
    entities: HashMap<String, String>,
    scope: Scope,
    /// Open elements with the prefixes that each declares.
    stack: Vec<(Element, Vec<String>)>,
}

impl Parser<'_> {
    fn parse(&mut self, source: &str, entity_depth: usize) -> Result<(), String> {
        let mut reader = Reader::from_str(source);
        reader.config_mut().check_end_names = false;
        let base = self.stack.len();
        loop {
            let position = reader.buffer_position();
            let failure = |message: String| format!("invalid XML at byte {position}: {message}");
            if self.max_attributes < usize::MAX {
                let rest = usize::try_from(position)
                    .ok()
                    .and_then(|at| source.get(at..));
                self.check_attribute_count(rest.unwrap_or_default())
                    .map_err(failure)?;
            }
            match reader.read_event().map_err(|e| failure(e.to_string()))? {
                Event::Start(event) => {
                    let element = self.element(&event).map_err(failure)?;
                    self.stack.push(element);
                }
                Event::Empty(event) => {
                    let (element, declared) = self.element(&event).map_err(failure)?;
                    self.scope.leave(declared);
                    self.close(element).map_err(failure)?;
                }
                Event::End(event) => {
                    if self.stack.len() <= base {
                        return Err(failure("unexpected end tag".into()));
                    }
                    let qualified = std::str::from_utf8(event.name().into_inner())
                        .map_err(|cause| failure(cause.to_string()))?;
                    let (prefix, name) = qualified.split_once(':').unwrap_or(("", qualified));
                    let namespace = self.scope.find(prefix).map_or("", |address| address);
                    let (open, _) = self.stack.last().expect("end tag has an open element");
                    if open.name != name || open.namespace.as_ref() != namespace {
                        return Err(failure(format!(
                            "end tag `{qualified}` does not match `{}`",
                            open.qualified_name()
                        )));
                    }
                    if let Some((element, declared)) = self.stack.pop() {
                        self.scope.leave(declared);
                        self.close(element).map_err(failure)?;
                    }
                }
                Event::Text(text) => {
                    let text = text.decode().map_err(|e| failure(e.to_string()))?;
                    self.text(&text).map_err(failure)?;
                }
                Event::CData(text) => {
                    let text = text.decode().map_err(|e| failure(e.to_string()))?;
                    self.text(&text).map_err(failure)?;
                }
                Event::GeneralRef(reference) => {
                    let name = reference.decode().map_err(|e| failure(e.to_string()))?;
                    if let Some(text) = self.character(&name) {
                        self.text(&text).map_err(failure)?;
                    } else if let Some(value) = self.entities.get(name.as_ref()).cloned() {
                        self.charge_expansion(&value, entity_depth)
                            .map_err(failure)?;
                        self.parse(&value, entity_depth + 1)?;
                    } else {
                        return Err(failure(format!("unresolved entity &{name};")));
                    }
                }
                Event::DocType(declaration) => {
                    let declaration = declaration.decode().map_err(|e| failure(e.to_string()))?;
                    self.declare_entities(&declaration);
                }
                Event::Eof => break,
                Event::Comment(_) | Event::PI(_) | Event::Decl(_) => {}
            }
        }
        if self.stack.len() == base {
            Ok(())
        } else {
            Err("missing end tag".into())
        }
    }

    /// The reader looks for the end of a tag before it gives any part of it, so
    /// count the values of a tag that begins here first. Each stands in quotes.
    fn check_attribute_count(&self, source: &str) -> Result<(), String> {
        let Some(mut rest) = source.strip_prefix('<') else {
            return Ok(());
        };
        if rest.starts_with(['!', '?', '/']) {
            return Ok(());
        }
        let mut count = 0;
        while let Some(at) = rest.find(['"', '\'', '>']) {
            let quote = if rest[at..].starts_with('"') {
                '"'
            } else {
                '\''
            };
            if rest[at..].starts_with('>') {
                break;
            }
            count += 1;
            if count > self.max_attributes {
                return Err(format!(
                    "an element has more than {} attributes",
                    self.max_attributes
                ));
            }
            let Some((_, after)) = rest[at + 1..].split_once(quote) else {
                break;
            };
            rest = after;
        }
        Ok(())
    }

    /// Text for a character reference or an entity that needs no declaration.
    fn character(&self, name: &str) -> Option<String> {
        if let Some(number) = name.strip_prefix('#') {
            let code = match number.strip_prefix(['x', 'X']) {
                Some(digits) => u32::from_str_radix(digits, 16).ok()?,
                None => number.parse().ok()?,
            };
            return char::from_u32(code)
                .filter(|ch| *ch != '\0')
                .map(String::from);
        }
        match name {
            "amp" => Some("&".into()),
            "lt" => Some("<".into()),
            "gt" => Some(">".into()),
            "quot" => Some("\"".into()),
            "apos" => Some("'".into()),
            _ if self.html_entities => crate::textile::entities::lookup(name).map(String::from),
            _ => None,
        }
    }

    fn charge_expansion(&mut self, value: &str, depth: usize) -> Result<(), String> {
        self.expanded += value.len();
        if depth >= MAX_ENTITY_DEPTH || self.expanded > MAX_COPIED_BYTES {
            return Err("entity expansion exceeds the limit".into());
        }
        Ok(())
    }

    fn count(&mut self) -> Result<(), String> {
        self.nodes += 1;
        if self.nodes > self.limits.max_nodes {
            return Err(format!("more than {} nodes", self.limits.max_nodes));
        }
        Ok(())
    }

    fn text(&mut self, text: &str) -> Result<(), String> {
        if text.is_empty() {
            return Ok(());
        }
        if let Some((parent, _)) = self.stack.last_mut()
            && let Some(Content::Text(last)) = parent.children.last_mut()
        {
            last.push_str(text);
            return Ok(());
        }
        self.count()?;
        self.push(Content::Text(text.to_owned()));
        Ok(())
    }

    /// Put a finished element where it belongs. Streaming ends with the first
    /// parent: elements in a later one stay in the tree.
    fn close(&mut self, element: Element) -> Result<(), String> {
        if let Some(stream) = &mut self.stream {
            // The outermost entry only collects the root.
            let open = self.stack.get(2..).unwrap_or_default();
            let is_at = |path: &[&str]| {
                path.split_last().is_some_and(|(last, parents)| {
                    element.has_plain_name(last)
                        && self.stack.len() == parents.len() + 2
                        && open
                            .iter()
                            .zip(parents)
                            .all(|((parent, _), name)| parent.has_plain_name(name))
                })
            };
            if is_at(stream.path) {
                self.nodes = self.nodes.saturating_sub(element.node_count());
                return (stream.visit)(element);
            }
            if is_at(&stream.path[..stream.path.len().saturating_sub(1)]) {
                self.stream = None;
            }
        }
        self.push(Content::Element(element));
        Ok(())
    }

    fn push(&mut self, content: Content) {
        if let Some((parent, _)) = self.stack.last_mut() {
            parent.children.push(content);
        }
    }

    fn element(&mut self, event: &BytesStart<'_>) -> Result<(Element, Vec<String>), String> {
        self.count()?;
        if self.stack.len() > self.limits.max_depth {
            return Err(format!(
                "elements nest deeper than {}",
                self.limits.max_depth
            ));
        }
        let qualified = std::str::from_utf8(event.name().into_inner())
            .map_err(|e| e.to_string())?
            .to_owned();
        let (prefix, name) = qualified.split_once(':').unwrap_or(("", &qualified));
        let mut attributes: Vec<(String, String)> = Vec::new();
        let mut namespaces: Namespaces = Vec::new();
        for attribute in event.attributes().with_checks(false) {
            let attribute = attribute.map_err(|e| e.to_string())?;
            let key = std::str::from_utf8(attribute.key.into_inner())
                .map_err(|e| e.to_string())?
                .to_owned();
            let raw = std::str::from_utf8(&attribute.value).map_err(|e| e.to_string())?;
            let value = self.attribute_value(raw, 0)?;
            if key == "xmlns" {
                namespaces.push((String::new(), value.into()));
            } else if let Some(prefix) = key.strip_prefix("xmlns:") {
                namespaces.push((prefix.to_owned(), value.into()));
            } else {
                attributes.push((key, value));
            }
        }
        let declared = self.scope.enter(namespaces);
        let resolve = |prefix: &str| self.scope.find(prefix).map(Rc::clone);
        let namespace = resolve(prefix).unwrap_or_default();
        let attribute_namespaces = attributes
            .iter()
            .enumerate()
            .filter_map(|(index, (key, _))| Some((index, resolve(key.split_once(':')?.0)?)))
            .collect();
        Ok((
            Element {
                name: name.to_owned(),
                prefix: prefix.to_owned(),
                namespace,
                attributes,
                attribute_namespaces,
                children: Vec::new(),
            },
            declared,
        ))
    }

    /// White space in attribute values is kept, as in Pandoc.
    fn attribute_value(&mut self, raw: &str, depth: usize) -> Result<String, String> {
        let mut value = String::with_capacity(raw.len());
        let mut rest = raw;
        while let Some(start) = rest.find('&') {
            value.push_str(&rest[..start]);
            let reference = &rest[start + 1..];
            let end = reference.find(';').ok_or("incomplete entity reference")?;
            let name = &reference[..end];
            if let Some(text) = self.character(name) {
                value.push_str(&text);
            } else if let Some(entity) = self.entities.get(name).cloned() {
                self.charge_expansion(&entity, depth)?;
                value.push_str(&self.attribute_value(&entity, depth + 1)?);
            } else {
                return Err(format!("unresolved entity &{name};"));
            }
            rest = &reference[end + 1..];
        }
        value.push_str(rest);
        Ok(value)
    }

    /// Remember the general entities that a document type declares with a
    /// literal value.
    fn declare_entities(&mut self, declaration: &str) {
        let mut rest = declaration;
        while let Some(start) = rest.find("<!") {
            rest = &rest[start..];
            if let Some(comment) = rest.strip_prefix("<!--") {
                rest = comment.split_once("-->").map_or("", |(_, after)| after);
                continue;
            }
            let Some(entity) = rest.strip_prefix("<!ENTITY") else {
                rest = &rest[2..];
                continue;
            };
            rest = entity;
            let entity = entity.trim_start();
            let Some((name, value)) = entity.split_once(char::is_whitespace) else {
                continue;
            };
            let value = value.trim_start();
            let Some(quote) = value.chars().next().filter(|first| "\"'".contains(*first)) else {
                continue;
            };
            if let Some((value, after)) = value[1..].split_once(quote) {
                // The first declaration of a name counts.
                self.entities
                    .entry(name.to_owned())
                    .or_insert_with(|| value.to_owned());
                rest = after;
            }
        }
    }
}

/// Bounds the text and nodes that a reader copies from one place of a
/// document to others. Content that is used once never reaches the limits.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CopyBudget {
    max_nodes: usize,
    nodes: usize,
    bytes: usize,
}

impl CopyBudget {
    pub(crate) fn new(max_nodes: usize) -> Self {
        Self {
            max_nodes,
            nodes: 0,
            bytes: 0,
        }
    }

    pub(crate) fn charge(&mut self, nodes: usize, bytes: usize) -> Result<(), String> {
        self.nodes = self.nodes.saturating_add(nodes);
        self.bytes = self.bytes.saturating_add(bytes);
        if self.nodes > self.max_nodes {
            return Err(format!("exceeds the {} node limit", self.max_nodes));
        }
        if self.bytes > MAX_COPIED_BYTES {
            return Err(format!("exceeds the {MAX_COPIED_BYTES} byte limit"));
        }
        Ok(())
    }
}

/// Inlines in which neighbours of the same kind are joined, as in Pandoc.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Inlines(pub(crate) Vec<Inline>);

impl Inlines {
    pub(crate) fn push(&mut self, inline: Inline) {
        let Some(last) = self.0.last_mut() else {
            self.0.push(inline);
            return;
        };
        match (last, inline) {
            (Inline::Space, Inline::Space)
            | (Inline::SoftBreak, Inline::Space | Inline::SoftBreak)
            | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => {}
            (last @ Inline::Space, inline @ (Inline::SoftBreak | Inline::LineBreak))
            | (last @ Inline::SoftBreak, inline @ Inline::LineBreak) => *last = inline,
            (Inline::Str(left), Inline::Str(right)) => left.push_str(&right),
            (Inline::Emph(left), Inline::Emph(right))
            | (Inline::Underline(left), Inline::Underline(right))
            | (Inline::Strong(left), Inline::Strong(right))
            | (Inline::Subscript(left), Inline::Subscript(right))
            | (Inline::Superscript(left), Inline::Superscript(right))
            | (Inline::Strikeout(left), Inline::Strikeout(right)) => left.extend(right),
            (_, inline) => self.0.push(inline),
        }
    }

    /// Only the inlines at the seam are joined.
    pub(crate) fn extend(&mut self, inlines: Vec<Inline>) {
        let mut inlines = inlines.into_iter();
        if let Some(first) = inlines.next() {
            self.push(first);
            self.0.extend(inlines);
        }
    }
}

impl From<Vec<Inline>> for Inlines {
    fn from(inlines: Vec<Inline>) -> Self {
        Self(inlines)
    }
}

/// Words and white space of character data.
pub(crate) fn words(text: &str) -> Vec<Inline> {
    let is_space = |character: char| matches!(character, ' ' | '\t' | '\n' | '\r');
    let mut inlines = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let in_space = is_space(first);
        let end = rest
            .find(|character| is_space(character) != in_space)
            .unwrap_or(rest.len());
        let (run, after) = rest.split_at(end);
        inlines.push(if !in_space {
            Inline::Str(run.to_owned())
        } else if run.contains(['\n', '\r']) {
            Inline::SoftBreak
        } else {
            Inline::Space
        });
        rest = after;
    }
    inlines.shrink_to_fit();
    inlines
}

/// Remove white space at both ends. Hard line breaks stay, as in Pandoc.
pub(crate) fn trimmed(mut inlines: Vec<Inline>) -> Vec<Inline> {
    let is_space = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    while inlines.last().is_some_and(is_space) {
        inlines.pop();
    }
    let start = inlines
        .iter()
        .position(|inline| !is_space(inline))
        .unwrap_or(inlines.len());
    inlines.drain(..start);
    inlines
}

/// Fit rows to a number of columns: spans are cut to the space there is,
/// extra cells are dropped and short rows filled with empty cells.
pub(crate) fn fitted_rows(rows: Vec<Row>, columns: usize) -> Vec<Row> {
    let count = rows.len();
    let mut occupied = vec![0usize; columns];
    rows.into_iter()
        .enumerate()
        .map(|(index, row)| {
            let mut cells = row.cells.into_iter();
            let mut fitted = Vec::new();
            let mut column = 0;
            while column < columns {
                if occupied[column] > 0 {
                    occupied[column] -= 1;
                    column += 1;
                    continue;
                }
                let mut cell = cells.next().unwrap_or(Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: 1,
                    column_span: 1,
                    blocks: Vec::new(),
                });
                let within =
                    |span: i64, limit: usize| usize::try_from(span).unwrap_or(1).clamp(1, limit);
                let wanted = within(cell.column_span, columns - column);
                let column_span = occupied[column..column + wanted]
                    .iter()
                    .take_while(|rows| **rows == 0)
                    .count();
                let row_span = within(cell.row_span, count - index);
                occupied[column..column + column_span].fill(row_span - 1);
                cell.column_span = i64::try_from(column_span).unwrap_or(1);
                cell.row_span = i64::try_from(row_span).unwrap_or(1);
                fitted.push(cell);
                column += column_span;
            }
            Row {
                attr: row.attr,
                cells: fitted,
            }
        })
        .collect()
}

/// Load the local images that a document shows.
pub(crate) fn load_images(document: &mut Document, context: &mut ConversionContext) {
    let mut urls = Vec::new();
    crate::xml_doc::visit_images(&document.blocks, &mut |target| {
        urls.push(target.url.clone());
    });
    for value in document.metadata.values() {
        if let MetaValue::Blocks(blocks) = value {
            crate::xml_doc::visit_images(blocks, &mut |target| urls.push(target.url.clone()));
        }
    }
    for url in urls {
        if let Ok(ResolvedResource::Embedded { asset, .. }) = context.resolve(&url)
            && let Some(logical_path) = asset.logical_paths.first().cloned()
        {
            let digest = asset.digest;
            if document.media.insert(asset).is_ok() {
                document.media_references.push(MediaReference {
                    logical_path,
                    digest,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_share_the_address_of_their_namespace() {
        let source = format!(
            r#"<r xmlns:n="{}"><n:a n:b=""/><n:a/></r>"#,
            "u".repeat(1000)
        );
        let content = parse(&source, ValidationLimits::default()).unwrap();
        let Content::Element(root) = &content[0] else {
            panic!("no root");
        };
        let children: Vec<_> = root.elements().collect();
        assert!(Rc::ptr_eq(&children[0].namespace, &children[1].namespace));
        assert!(Rc::ptr_eq(
            &children[0].namespace,
            &children[0].attribute_namespaces[0].1
        ));
    }

    #[test]
    fn the_innermost_declaration_of_a_prefix_counts() {
        let source = r#"<r xmlns="d" xmlns:a="1" xmlns:a="2"><a:x a:k=""/><m xmlns:a="3" xmlns=""><a:x b:k=""/><e/></m><a:x/><e/><a:y xmlns:a="4"/><a:x/></r>"#;
        let mut found = Vec::new();
        let mut open = parse(source, ValidationLimits::default()).unwrap();
        while !open.is_empty() {
            let Content::Element(mut element) = open.remove(0) else {
                continue;
            };
            let keys = element.attribute_namespaces.iter();
            let keys: Vec<_> = keys.map(|(_, address)| address.to_string()).collect();
            found.push(format!("{}={}{keys:?}", element.name, element.namespace));
            open.splice(0..0, std::mem::take(&mut element.children));
        }
        assert_eq!(
            found.join(" "),
            r#"r=d[] x=1["1"] m=[] x=3[] e=[] x=1[] e=d[] y=4[] x=1[]"#
        );
        assert!(
            parse(
                "<r xmlns:a='1'><m xmlns:a='2'></a:m></r>",
                ValidationLimits::default()
            )
            .is_err()
        );
    }

    #[test]
    fn many_namespaces_take_linear_time() {
        let limit = std::time::Duration::from_secs(4);
        crate::linear_time::assert_linear("namespaces", 1 << 20, limit, |size| {
            let names: String = (0..size / 24)
                .map(|at| format!(" xmlns:n{at}='u'"))
                .collect();
            for prefix in ["z", "undeclared"] {
                let attributes = format!(" {prefix}:x=''").repeat(size / 14);
                let elements = format!("<{prefix}:e/>").repeat(size / 14);
                let source = format!("<r{names} xmlns:z='v'{attributes}>{elements}</r>");
                parse(&source, ValidationLimits::default()).unwrap();
            }
        });
    }

    #[test]
    fn end_tags_match_expanded_names_not_namespace_prefixes() {
        let limits = ValidationLimits::default();
        for source in [
            r#"<a:r xmlns:a="u" xmlns:b="u"><a:x></b:x></a:r>"#,
            r#"<r xmlns:a="u"><a:x xmlns:b="u"></b:x></r>"#,
            r#"<r xmlns="u" xmlns:b="u"><x></b:x></r>"#,
        ] {
            assert!(parse(source, limits).is_ok(), "{source}");
        }
        for source in [
            r#"<a:r xmlns:a="u" xmlns:b="v"><a:x></b:x></a:r>"#,
            r#"<r xmlns:a="u" xmlns:b="u"><a:x></b:y></r>"#,
        ] {
            assert!(parse(source, limits).is_err(), "{source}");
        }
    }

    #[test]
    fn streamed_elements_leave_the_tree_and_the_node_count() {
        let rows = "<row><c>1</c></row>".repeat(50);
        let source = format!("<s><row/><data><x:row/>{rows}<row/></data><data><row/></data></s>");
        let limits = ValidationLimits {
            max_nodes: 20,
            max_depth: 10,
        };
        let mut count = 0;
        let rest = parse_streaming(&source, limits, &["data", "row"], &mut |_| {
            count += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(count, 51);
        let Content::Element(root) = &rest[0] else {
            panic!("no root");
        };
        assert_eq!(
            root.inner_markup(),
            "<row /><data><x:row /></data><data><row /></data>"
        );
        assert!(parse(&source, limits).unwrap_err().contains("nodes"));
    }
}
