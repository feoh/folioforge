//! FictionBook 2 input.

use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tab_options::normalize_source;
use crate::xml_tree::{Content, CopyBudget, Element, Inlines, XLINK, parse, words};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use folio_core::model::{
    Attr, Block, DiagnosticCode, Document, Inline, MediaReference, MetaValue, Target,
};
use folio_core::resource::ConversionContext;
use std::collections::{BTreeMap, HashMap};

const FORMAT: &str = "fb2";
const FICTION_BOOK: &str = "http://www.gribuser.ru/xml/fictionbook/2.0";

pub struct Fb2Reader;

impl Reader for Fb2Reader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context
            .check_input_size(source.len())
            .map_err(|e| fail(e.to_string()))?;
        let source =
            std::str::from_utf8(source).map_err(|e| fail(format!("input is not UTF-8: {e}")))?;
        let source = normalize_source(
            source,
            options.tab_stop.unwrap_or(4),
            options.preserve_tabs,
            FORMAT,
            usize::try_from(context.max_input_bytes()).unwrap_or(usize::MAX),
        )
        .map_err(fail)?;
        let limits = context.validation_limits();
        let content = parse(&source, limits).map_err(fail)?;
        let root = root_element(&content).map_err(fail)?;
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        if root.name != "FictionBook" {
            return Ok(document);
        }
        let mut reader = Fb2 {
            level: 1,
            notes: HashMap::new(),
            copies: CopyBudget::new(limits.max_nodes),
            metadata: BTreeMap::new(),
            error: None,
            unexpected: Vec::new(),
            place: 0,
        };
        // References inside the notes themselves stay links.
        let mut notes = HashMap::new();
        for section in root
            .named("body")
            .filter(|body| is_notes(body))
            .flat_map(|body| body.named("section"))
        {
            if let Some(identifier) = section.attribute("id") {
                let note = Note {
                    blocks: reader.note(section),
                    nodes: section.node_count(),
                    bytes: section.text().len(),
                };
                notes.insert(identifier, note);
            }
        }
        for (place, element) in root.elements().enumerate() {
            reader.place = place + 1;
            match element.name.as_str() {
                "description" => {
                    for information in element.named("title-info") {
                        reader.title_information(information);
                    }
                }
                "binary" => load_binary(element, &mut document, context)?,
                "body" | "stylesheet" => {}
                _ => reader.skip(element, root),
            }
        }
        reader.notes = notes;
        for (place, body) in root.elements().enumerate() {
            if body.name == "body" && !is_notes(body) {
                reader.place = place + 1;
                document.blocks.extend(reader.blocks(body, BODY));
            }
        }
        reader.unexpected.sort_by_key(|(place, _)| *place);
        for (_, warning) in reader.unexpected {
            context.warn_of_mistake(warning);
        }
        if let Some(message) = reader.error {
            return Err(fail(message));
        }
        document.metadata = reader.metadata;
        Ok(document)
    }
}

fn fail(message: impl Into<String>) -> FormatError {
    FormatError::new(FORMAT, message)
}

fn root_element(content: &[Content]) -> Result<&Element, String> {
    let mut root = None;
    for content in content {
        match content {
            Content::Element(element) if root.is_none() => root = Some(element),
            Content::Text(text) if text.trim().is_empty() => {}
            _ => return Err("invalid XML: content outside of the root element".into()),
        }
    }
    root.ok_or_else(|| "invalid XML: missing root element".into())
}

fn is_notes(body: &Element) -> bool {
    body.value("name") == "notes"
}

/// Keep an embedded file under its identifier. Data that cannot be decoded
/// and names that are not safe paths are left out.
fn load_binary(
    element: &Element,
    document: &mut Document,
    context: &mut ConversionContext,
) -> Result<(), FormatError> {
    let Some(identifier) = element.attribute("id") else {
        return Ok(());
    };
    let Some(bytes) = decode_base64(&element.own_text()) else {
        return Ok(());
    };
    let media_type = element.attribute("content-type").map(str::to_owned);
    let asset = match context.register_internal(identifier.to_owned(), media_type, bytes) {
        Ok(asset) => asset,
        Err(error) if error.code == DiagnosticCode::InvalidMediaPath => {
            context.warn(error.code, error.message, error.cause);
            return Ok(());
        }
        Err(error) => return Err(fail(error.to_string())),
    };
    let digest = asset.digest;
    document
        .media
        .insert(asset)
        .map_err(|e| fail(e.to_string()))?;
    document.media_references.push(MediaReference {
        logical_path: identifier.to_owned(),
        digest,
    });
    Ok(())
}

pub(super) fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let compact: Vec<u8> = input
        .bytes()
        .filter(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
        .collect();
    STANDARD.decode(compact).ok()
}

/// Elements that each kind of content may hold; others are skipped with a
/// warning, and tables without one.
const BODY: &[&str] = &["image", "title", "epigraph", "section"];
const SECTION: &[&str] = &[
    "title",
    "epigraph",
    "image",
    "annotation",
    "section",
    "p",
    "poem",
    "subtitle",
    "cite",
    "empty-line",
    "table",
];
const ANNOTATION: &[&str] = &["p", "poem", "cite", "subtitle", "empty-line", "table"];
const CITE: &[&str] = &[
    "p",
    "poem",
    "subtitle",
    "empty-line",
    "text-author",
    "table",
];
const EPIGRAPH: &[&str] = &["p", "poem", "cite", "empty-line", "text-author"];
const POEM: &[&str] = &[
    "title",
    "subtitle",
    "epigraph",
    "stanza",
    "text-author",
    "date",
];
const STANZA: &[&str] = &["title", "subtitle", "v"];

struct Note {
    blocks: Vec<Block>,
    nodes: usize,
    bytes: usize,
}

struct Fb2<'a> {
    /// Level of the headings of the current section.
    level: i64,
    notes: HashMap<&'a str, Note>,
    copies: CopyBudget,
    metadata: BTreeMap<String, MetaValue>,
    error: Option<String>,
    /// The warnings of skipped elements, each with the place of the part of the
    /// root that it is in. Notes are first.
    unexpected: Vec<(usize, String)>,
    place: usize,
}

fn class_attr(identifier: &str, class: &str) -> Attr {
    Attr {
        identifier: identifier.to_owned(),
        classes: vec![class.to_owned()],
        ..Attr::empty()
    }
}

/// Text directly inside an element as words and spaces.
fn own_words(element: &Element) -> Vec<Inline> {
    words(&element.own_text())
}

/// Address of an image. A leading number sign refers to an embedded file.
fn image_address(element: &Element) -> Option<&str> {
    let address = element.attribute_in(XLINK, "href")?;
    Some(address.strip_prefix('#').unwrap_or(address))
}

fn image_description(element: &Element) -> Vec<Inline> {
    element
        .attribute("alt")
        .map(|text| Inline::Str(text.to_owned()))
        .into_iter()
        .collect()
}

impl Fb2<'_> {
    fn skip(&mut self, element: &Element, parent: &Element) {
        let warning = format!("Unexpected XML element {} in {}", element.name, parent.name);
        self.unexpected.push((self.place, warning));
    }

    fn blocks(&mut self, element: &Element, allowed: &[&str]) -> Vec<Block> {
        let mut blocks = Vec::new();
        for child in element.elements() {
            let name = child.name.as_str();
            if !allowed.contains(&name) {
                // The number of a note is no mistake.
                if (element.name.as_str(), name) != ("section", "title") {
                    self.skip(child, element);
                }
                continue;
            }
            match name {
                "p" | "text-author" => blocks.push(Block::Para(self.inlines(child))),
                "date" => blocks.push(Block::Para(own_words(child))),
                "title" => {
                    let title = self.title(child);
                    blocks.push(Block::Header(self.level, Attr::empty(), title));
                }
                "subtitle" => {
                    let title = self.inlines(child);
                    let attr = class_attr("", "unnumbered");
                    blocks.push(Block::Header(self.level, attr, title));
                }
                "image" => {
                    if let Some(address) = image_address(child) {
                        let attr = Attr {
                            identifier: child.value("id").to_owned(),
                            ..Attr::empty()
                        };
                        let target = Target {
                            url: address.to_owned(),
                            title: child.value("title").to_owned(),
                        };
                        let image = Inline::Image(attr, image_description(child), target);
                        blocks.push(Block::Para(vec![image]));
                    }
                }
                "section" => {
                    self.level += 1;
                    let content = self.blocks(child, SECTION);
                    self.level -= 1;
                    blocks.push(Block::Div(
                        class_attr(child.value("id"), "section"),
                        content,
                    ));
                }
                "epigraph" => {
                    let content = self.blocks(child, EPIGRAPH);
                    blocks.push(Block::Div(
                        class_attr(child.value("id"), "epigraph"),
                        content,
                    ));
                }
                "annotation" => blocks.extend(self.blocks(child, ANNOTATION)),
                "cite" => blocks.push(Block::BlockQuote(self.blocks(child, CITE))),
                "poem" => blocks.extend(self.blocks(child, POEM)),
                "stanza" => {
                    // Verses follow each other in one line block per stanza.
                    let mut stanza: Vec<Block> = Vec::new();
                    for block in self.blocks(child, STANZA) {
                        match (stanza.last_mut(), block) {
                            (Some(Block::LineBlock(lines)), Block::LineBlock(more)) => {
                                lines.extend(more);
                            }
                            (_, block) => stanza.push(block),
                        }
                    }
                    blocks.extend(stanza);
                }
                "v" => blocks.push(Block::LineBlock(vec![self.inlines(child)])),
                "empty-line" => blocks.push(Block::HorizontalRule),
                _ => {}
            }
        }
        blocks
    }

    /// The paragraphs of a title with line breaks between them.
    fn title(&mut self, element: &Element) -> Vec<Inline> {
        let mut title = Inlines::default();
        for (index, part) in element
            .elements()
            .filter(|part| matches!(part.name.as_str(), "p" | "empty-line"))
            .enumerate()
        {
            if index > 0 {
                title.push(Inline::LineBreak);
            }
            if part.name == "p" {
                title.extend(self.inlines(part));
            }
        }
        title.0
    }

    fn note(&mut self, section: &Element) -> Vec<Block> {
        let without_title: Vec<&str> = SECTION
            .iter()
            .copied()
            .filter(|name| *name != "title")
            .collect();
        self.blocks(section, &without_title)
    }

    fn inlines(&mut self, element: &Element) -> Vec<Inline> {
        let mut inlines = Inlines::default();
        let is_link = element.name == "a";
        for child in &element.children {
            match child {
                Content::Text(text) => inlines.extend(words(text)),
                // A link directly inside a link is dropped.
                Content::Element(element) if is_link && element.name == "a" => {}
                Content::Element(element) => {
                    if let Some(inline) = self.inline(element) {
                        inlines.push(inline);
                    }
                }
            }
        }
        inlines.0
    }

    fn inline(&mut self, element: &Element) -> Option<Inline> {
        Some(match element.name.as_str() {
            "strong" => Inline::Strong(self.inlines(element)),
            "emphasis" => Inline::Emph(self.inlines(element)),
            "strikethrough" => Inline::Strikeout(self.inlines(element)),
            "sub" => Inline::Subscript(self.inlines(element)),
            "sup" => Inline::Superscript(self.inlines(element)),
            "code" => Inline::Code(Attr::empty(), element.own_text()),
            "style" => {
                let name = element.attribute("name")?;
                Inline::Span(class_attr("", name), self.inlines(element))
            }
            "a" => {
                let address = element.attribute_in(XLINK, "href")?;
                if element.value("type") == "note"
                    && let Some(note) = address
                        .strip_prefix('#')
                        .and_then(|identifier| self.notes.get(identifier))
                {
                    if let Err(message) = self.copies.charge(note.nodes, note.bytes) {
                        self.error = Some(format!("note expansion {message}"));
                        return None;
                    }
                    return Some(Inline::Note(note.blocks.clone()));
                }
                let target = Target {
                    url: address.to_owned(),
                    title: String::new(),
                };
                Inline::Link(Attr::empty(), self.inlines(element), target)
            }
            "image" => {
                let target = Target {
                    url: image_address(element)?.to_owned(),
                    title: String::new(),
                };
                Inline::Image(Attr::empty(), image_description(element), target)
            }
            _ => return None,
        })
    }

    fn title_information(&mut self, element: &Element) {
        for element in element.elements() {
            let (field, value) = match element.name.as_str() {
                "author" => {
                    let author = MetaValue::Inlines(author(element));
                    if let Some(MetaValue::List(authors)) = self.metadata.get_mut("author") {
                        authors.push(author);
                        continue;
                    }
                    ("author", MetaValue::List(vec![author]))
                }
                "book-title" => ("title", MetaValue::Inlines(own_words(element))),
                "date" => ("date", MetaValue::Inlines(own_words(element))),
                "annotation" => {
                    let blocks = self.blocks(element, ANNOTATION);
                    ("abstract", MetaValue::Blocks(blocks))
                }
                "keywords" => {
                    let keywords = element.own_text();
                    let keywords = keywords
                        .split(',')
                        .map(|keyword| MetaValue::String(keyword.trim().to_owned()))
                        .collect();
                    ("keywords", MetaValue::List(keywords))
                }
                "coverpage" => {
                    let image = element
                        .named("image")
                        .find(|image| *image.namespace == *FICTION_BOOK);
                    match image.and_then(image_address) {
                        Some(address) => ("cover-image", MetaValue::String(address.to_owned())),
                        None => continue,
                    }
                }
                _ => continue,
            };
            self.metadata.insert(field.to_owned(), value);
        }
    }
}

/// Parts of a name and of an address, separated by spaces.
fn author(element: &Element) -> Vec<Inline> {
    let mut author = Inlines::default();
    let parts = element.elements().filter(|part| {
        matches!(
            part.name.as_str(),
            "first-name" | "middle-name" | "last-name" | "nickname" | "home-page" | "email"
        )
    });
    for (index, part) in parts.enumerate() {
        if index > 0 {
            author.push(Inline::Space);
        }
        author.extend(own_words(part));
    }
    author.0
}
