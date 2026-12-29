//! WordprocessingML to the document model.
mod blocks;
mod fields;
pub(crate) mod inlines;
mod parts;
#[cfg(test)]
mod tests;

use self::{
    fields::FieldFrame,
    inlines::{Wrapper, extend, for_each_inline_list, settle, stack, stack_open, text},
    parts::{Numbering, Relationship, Styles, VerticalAlign, read_relationships},
};
use super::{
    math, symbols,
    xml::{self, Element, Node},
};
use crate::extensions::Extensions;
use crate::{
    package::{NodeBudget, Package, PackageError, PackageLimits},
    registry::{FormatError, FormatOptions, Reader, TrackChanges},
    tiki::identifiers::{IdentifierOptions, UniqueNames, inline_list_to_identifier},
};
use folio_core::{
    model::{
        Attr, Block, DiagnosticCode, Document, Inline, MathType, MediaReference, MetaValue, Target,
    },
    resource::{ConversionContext, NodeAllowance},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io::Cursor,
};

const FORMAT: &str = "docx";
const VERBATIM_STYLE: &str = "verbatim char";
/// Bytes that references to notes and comments may bring into the text.
const MAX_REPEATED_TEXT: usize = 64 * 1024 * 1024;
/// English Metric Units per inch.
const EMU_PER_INCH: f64 = 914_400.0;

pub struct DocxReader;

impl Reader for DocxReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context
            .check_input_size(source.len())
            .map_err(|error| FormatError::new(FORMAT, error.message))?;
        read(source, ReaderSettings::new(options)?, context)
    }
}

pub(super) struct ReaderSettings {
    track_changes: TrackChanges,
    styles: bool,
    empty_paragraphs: bool,
    citations: bool,
    identifiers: IdentifierOptions,
}

impl ReaderSettings {
    fn new(options: &FormatOptions) -> Result<Self, FormatError> {
        let extensions = Extensions::of_reader(FORMAT, options)?;
        Ok(Self {
            track_changes: options.track_changes.unwrap_or(TrackChanges::Accept),
            styles: extensions.has("styles"),
            empty_paragraphs: extensions.has("empty_paragraphs"),
            citations: extensions.has("citations"),
            identifiers: IdentifierOptions {
                // Pandoc's reader names headings whether or not this is on.
                auto: true,
                ..extensions.identifiers()
            },
        })
    }
}

pub(super) struct Notes {
    entries: HashMap<String, Element>,
    relationships: HashMap<String, Relationship>,
}

pub(super) struct Parts {
    /// Names of everything in the package.
    members: HashSet<String>,
    styles: Styles,
    numbering: Numbering,
    /// Directory of the main document, which relationship targets start from.
    directory: String,
    relationships: HashMap<String, Relationship>,
    footnotes: Notes,
    endnotes: Notes,
    comments: HashMap<String, Element>,
}

fn package_error(error: PackageError) -> FormatError {
    FormatError::new(FORMAT, error.to_string())
}

fn read_part(
    package: &mut Package<Cursor<&[u8]>>,
    name: &str,
    max_depth: usize,
    nodes: &mut NodeBudget,
    allowance: NodeAllowance,
) -> Result<Option<Element>, FormatError> {
    if !package.contains(name) {
        return Ok(None);
    }
    let bytes = package.read(name).map_err(package_error)?;
    nodes.raise(allowance.for_package(package.total_read()));
    xml::parse(&bytes, max_depth, nodes)
        .map(Some)
        .map_err(|error| FormatError::new(FORMAT, format!("{name}: {error}")))
}

pub(super) fn relationships_part(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((directory, file)) => format!("{directory}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

/// Package path of a relationship target, or `None` if it leaves the package.
pub(super) fn resolve_target(directory: &str, target: &str) -> Option<String> {
    let mut path = match target.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => directory
            .split('/')
            .filter(|part| !part.is_empty())
            .collect(),
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                path.pop()?;
            }
            part => path.push(part),
        }
    }
    Some(path.join("/"))
}

/// Notes or comments of a part, by `w:id`.
fn entries_by_id(root: Option<Element>, name: &str) -> HashMap<String, Element> {
    root.map(|root| root.children)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|child| match child {
            Node::Element(element) if element.name == name => {
                Some((element.attr("w:id")?.to_owned(), element))
            }
            _ => None,
        })
        .collect()
}

struct Loader<'a> {
    package: Package<Cursor<&'a [u8]>>,
    max_depth: usize,
    nodes: NodeBudget,
    allowance: NodeAllowance,
}

impl Loader<'_> {
    fn part(&mut self, name: &str) -> Result<Option<Element>, FormatError> {
        read_part(
            &mut self.package,
            name,
            self.max_depth,
            &mut self.nodes,
            self.allowance,
        )
    }

    fn relationships(&mut self, part: &str) -> Result<HashMap<String, Relationship>, FormatError> {
        Ok(self
            .part(&relationships_part(part))?
            .map(|root| read_relationships(&root))
            .unwrap_or_default())
    }

    fn main_part(&mut self) -> Result<String, FormatError> {
        self.relationships("")?
            .into_values()
            .find(|relationship| relationship.kind.ends_with("/officeDocument"))
            .and_then(|relationship| resolve_target("", &relationship.target))
            .ok_or_else(|| FormatError::new(FORMAT, "package names no main Word document"))
    }

    fn load(&mut self, main: &str) -> Result<Parts, FormatError> {
        let directory = main
            .rsplit_once('/')
            .map_or("", |(directory, _)| directory)
            .to_owned();
        let relationships = self.relationships(main)?;
        let locate = |kind: &str| {
            relationships
                .values()
                .filter(|relationship| !relationship.external && relationship.kind.ends_with(kind))
                .filter_map(|relationship| resolve_target(&directory, &relationship.target))
                .min()
        };
        let sibling = |file: &str| {
            if directory.is_empty() {
                file.to_owned()
            } else {
                format!("{directory}/{file}")
            }
        };
        let styles = locate("/styles").unwrap_or_else(|| sibling("styles.xml"));
        let numbering = locate("/numbering").unwrap_or_else(|| sibling("numbering.xml"));
        let footnotes = locate("/footnotes").unwrap_or_else(|| sibling("footnotes.xml"));
        let endnotes = locate("/endnotes").unwrap_or_else(|| sibling("endnotes.xml"));
        let comments = locate("/comments").unwrap_or_else(|| sibling("comments.xml"));
        Ok(Parts {
            members: self.package.names().map(str::to_owned).collect(),
            styles: self
                .part(&styles)?
                .map(|root| Styles::read(&root))
                .unwrap_or_default(),
            numbering: self
                .part(&numbering)?
                .map(|root| Numbering::read(&root))
                .unwrap_or_default(),
            footnotes: Notes {
                entries: entries_by_id(self.part(&footnotes)?, "w:footnote"),
                relationships: self.relationships(&footnotes)?,
            },
            endnotes: Notes {
                entries: entries_by_id(self.part(&endnotes)?, "w:endnote"),
                relationships: self.relationships(&endnotes)?,
            },
            comments: entries_by_id(self.part(&comments)?, "w:comment"),
            directory,
            relationships,
        })
    }
}

fn read(
    source: &[u8],
    options: ReaderSettings,
    context: &mut ConversionContext,
) -> Result<Document, FormatError> {
    let max_depth = context.max_xml_depth();
    let limits = PackageLimits::for_archive(context, source.len());
    let allowance = context.node_allowance();
    let mut loader = Loader {
        package: Package::open(Cursor::new(source), limits).map_err(package_error)?,
        max_depth,
        nodes: NodeBudget::new(allowance.for_package(0)),
        allowance,
    };
    let main = loader.main_part()?;
    let root = loader
        .part(&main)?
        .ok_or_else(|| FormatError::new(FORMAT, "main Word document is missing"))?;
    let body = root
        .child("w:body")
        .filter(|_| root.name == "w:document")
        .ok_or_else(|| FormatError::new(FORMAT, "main Word document has no document body"))?;
    let parts = loader.load(&main)?;
    context.allow_document_nodes(allowance.for_package(loader.package.total_read()));

    let mut converter = Converter {
        parts: &parts,
        options: &options,
        note_relationships: None,
        in_note: false,
        lists: blocks::ListContext::default(),
        fields: Vec::new(),
        dropped_fields: BTreeSet::new(),
        references: BTreeMap::new(),
        list_counters: HashMap::new(),
        anchors: HashMap::new(),
        anchor_names: HashMap::new(),
        used_identifiers: UniqueNames::default(),
        previous_anchor: None,
        in_revision: false,
        open_comments: Vec::new(),
        simplified_comments: BTreeSet::new(),
        expansion_left: context.validation_limits().max_nodes,
        expansion_bytes_left: MAX_REPEATED_TEXT,
        merged_paragraph: None,
        drop_cap: Vec::new(),
        images: Vec::new(),
    };
    let mut document = Document {
        api_version: vec![1, 23, 1, 2],
        ..Document::empty()
    };
    let content = blocks::unwrap_content_controls(body);
    let leading = converter.metadata(&content, &mut document.metadata);
    document.blocks = converter.body(&content[leading..]);
    if converter.expansion_left == 0 {
        return Err(FormatError::new(
            FORMAT,
            "notes and comments expand to more than the node limit",
        ));
    }
    converter.resolve_anchors(&mut document.blocks);
    let references = std::mem::take(&mut converter.references);
    if !references.is_empty() {
        let references = references.into_values().map(MetaValue::Map).collect();
        document
            .metadata
            .insert("references".into(), MetaValue::List(references));
    }
    for id in &converter.simplified_comments {
        context.warn(
            DiagnosticCode::InvalidSourceSpan,
            format!("Docx comment {id} will not retain formatting"),
            None,
        );
    }

    for name in &converter.dropped_fields {
        context.warn(
            DiagnosticCode::InvalidSourceSpan,
            format!("the text of the Word field {name:?} is left out"),
            None,
        );
    }

    let images = std::mem::take(&mut converter.images);
    let mut seen = HashSet::new();
    for image in images {
        if !seen.insert(image.logical_path.clone()) || !loader.package.contains(&image.member) {
            continue;
        }
        let bytes = loader.package.read(&image.member).map_err(package_error)?;
        let asset = context
            .register_internal(
                image.logical_path.clone(),
                media_type(&image.logical_path).map(str::to_owned),
                bytes,
            )
            .map_err(|error| FormatError::new(FORMAT, error.to_string()))?;
        let digest = asset.digest;
        document
            .media
            .insert(asset)
            .map_err(|error| FormatError::new(FORMAT, error.to_string()))?;
        document.media_references.push(MediaReference {
            logical_path: image.logical_path,
            digest,
        });
    }
    Ok(document)
}

pub(crate) fn media_type(path: &str) -> Option<&'static str> {
    let extension = path.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "emf" => "image/x-emf",
        "wmf" => "image/x-wmf",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        _ => return None,
    })
}

struct EmbeddedImage {
    member: String,
    logical_path: String,
}

struct Converter<'a> {
    parts: &'a Parts,
    options: &'a ReaderSettings,
    /// Relationships of the note part being read, if any.
    note_relationships: Option<&'a HashMap<String, Relationship>>,
    in_note: bool,
    lists: blocks::ListContext,
    fields: Vec<FieldFrame>,
    /// Names of the simple fields whose text is not read.
    dropped_fields: BTreeSet<String>,
    /// Items that citation fields describe, by identifier.
    references: BTreeMap<String, crate::csl::Reference>,
    list_counters: HashMap<(String, u32), i64>,
    /// Bookmark name to the identifier it ended up with.
    anchors: HashMap<String, String>,
    /// The names of [`Self::anchors`] that lead to each identifier.
    anchor_names: HashMap<String, Vec<String>>,
    used_identifiers: UniqueNames,
    /// The bookmark just read, which one at the same place joins.
    previous_anchor: Option<String>,
    in_revision: bool,
    /// Comments being read, outermost first.
    open_comments: Vec<&'a str>,
    /// Comments that lost their structure.
    simplified_comments: BTreeSet<&'a str>,
    /// How many elements of notes and comments may still be read.
    expansion_left: usize,
    expansion_bytes_left: usize,
    /// Text of a paragraph whose end mark a revision removed.
    merged_paragraph: Option<Vec<Inline>>,
    drop_cap: Vec<Inline>,
    images: Vec<EmbeddedImage>,
}

fn revision_attr(class: &str, revision: &Element) -> Attr {
    let mut attr = Attr {
        classes: vec![class.to_owned()],
        ..Attr::empty()
    };
    for (name, key) in [("w:author", "author"), ("w:date", "date")] {
        if let Some(value) = revision.attr(name) {
            attr.key_values.push((key.to_owned(), value.to_owned()));
        }
    }
    attr
}

fn custom_style_attr(name: &str) -> Attr {
    Attr {
        key_values: vec![("custom-style".to_owned(), name.to_owned())],
        ..Attr::empty()
    }
}

fn anchor_attr(identifier: &str) -> Attr {
    Attr {
        identifier: identifier.to_owned(),
        classes: vec!["anchor".to_owned()],
        ..Attr::empty()
    }
}

fn is_anchor(attr: &Attr) -> bool {
    attr.classes == ["anchor"]
}

/// `w:t` text, or the characters a symbol font shows for it.
fn symbol_text(source: &str, font: Option<&str>) -> String {
    let Some(font) = font else {
        return source.to_owned();
    };
    source
        .chars()
        .map(|character| symbols::character(font, u32::from(character)).unwrap_or(character))
        .collect()
}

fn image_size(emu: Option<&str>) -> Option<String> {
    let inches = emu?.parse::<f64>().ok()? / EMU_PER_INCH;
    Some(format!("{}in", super::haskell_double(inches)))
}

impl<'a> Converter<'a> {
    /// Leading title, author, date and abstract paragraphs; returns how many
    /// elements they take up.
    fn metadata(
        &mut self,
        content: &[&Element],
        metadata: &mut BTreeMap<String, MetaValue>,
    ) -> usize {
        let mut fields: BTreeMap<&str, Vec<Vec<Inline>>> = BTreeMap::new();
        let mut consumed = 0;
        for (index, element) in content.iter().enumerate() {
            if element.name != "w:p" {
                break;
            }
            let properties = element.child("w:pPr");
            let name = properties
                .and_then(|properties| properties.child_val("w:pStyle"))
                .and_then(|id| self.parts.styles.paragraph_name(id))
                .unwrap_or_default()
                .to_ascii_lowercase();
            let key = ["title", "subtitle", "author", "date", "abstract"]
                .into_iter()
                .find(|key| *key == name);
            let style_id = properties.and_then(|properties| properties.child_val("w:pStyle"));
            let is_text =
                self.numbering_of(properties, style_id).is_none() && !self.is_heading(style_id);
            let Some(key) = key.filter(|_| is_text) else {
                if is_text
                    && properties.is_none_or(|properties| properties.child("w:pBdr").is_none())
                    && element.elements().all(is_blank_part)
                {
                    consumed = index + 1;
                    continue;
                }
                break;
            };
            let children = element.elements().collect::<Vec<_>>();
            let mut value = self.inlines(&children);
            self.flush_fields(&mut value);
            settle(&mut value);
            fields.entry(key).or_default().push(value);
            consumed = index + 1;
        }
        for (key, mut values) in fields {
            let value = match (key, values.len()) {
                ("author", 2..) => {
                    MetaValue::List(values.into_iter().map(MetaValue::Inlines).collect())
                }
                ("abstract", 2..) => {
                    MetaValue::Blocks(values.into_iter().map(Block::Para).collect())
                }
                _ => MetaValue::Inlines(values.pop().unwrap_or_default()),
            };
            metadata.insert(key.to_owned(), value);
        }
        consumed
    }

    fn inlines(&mut self, children: &[&Element]) -> Vec<Inline> {
        let mut output = Vec::new();
        for child in children {
            self.inline(child, &mut output);
        }
        output
    }

    fn inline(&mut self, element: &Element, output: &mut Vec<Inline>) {
        match element.name.as_str() {
            "w:r" => self.run(element, output),
            "w:hyperlink" => {
                let content = self.settled_children(element);
                let target = self.hyperlink_target(element);
                let link = stack(vec![Wrapper::Link(Attr::empty(), target)], content);
                self.emit(output, link);
            }
            "w:fldSimple" if element.attr("w:instr").is_none_or(fields::is_unreadable) => {
                let instruction = element.attr("w:instr").unwrap_or_default();
                let name = instruction.split_whitespace().next().unwrap_or_default();
                self.dropped_fields.insert(name.to_owned());
            }
            "w:fldSimple" => {
                let content = self.settled_children(element);
                let instruction = element.attr("w:instr");
                let content = match instruction.and_then(|text| self.field_meaning(text)) {
                    Some(meaning) => Self::field_result(meaning, content),
                    None => content,
                };
                self.emit(output, content);
            }
            "w:smartTag" | "w:customXml" | "w:sdtContent" => {
                for child in element.elements() {
                    self.inline(child, output);
                }
            }
            "w:sdt" => {
                if let Some(content) = element.child("w:sdtContent") {
                    self.inline(content, output);
                }
            }
            "w:ins" | "w:moveTo" => self.revision(element, true, output),
            "w:del" | "w:moveFrom" => self.revision(element, false, output),
            "w:bookmarkStart" => {
                let Some(name) = element.attr("w:name") else {
                    return;
                };
                if name == "_GoBack" {
                    self.previous_anchor = None;
                } else if let Some(previous) = self.previous_anchor.clone() {
                    self.add_anchor(name, &previous);
                } else {
                    let identifier = if self.used_identifiers.insert(name) {
                        name.to_owned()
                    } else {
                        self.generated_identifier(&[Inline::Str(name.to_owned())])
                    };
                    self.add_anchor(name, &identifier);
                    self.emit(output, vec![Inline::Span(anchor_attr(&identifier), vec![])]);
                    self.previous_anchor = Some(identifier);
                }
            }
            "m:oMath" => {
                let math = Inline::Math(MathType::InlineMath, math::omml_to_tex(&[element]));
                self.emit(output, vec![math]);
            }
            "m:oMathPara" => {
                let formulas = element
                    .elements()
                    .filter(|child| child.name == "m:oMath")
                    .collect::<Vec<_>>();
                let math = Inline::Math(MathType::DisplayMath, math::omml_to_tex(&formulas));
                self.emit(output, vec![math]);
            }
            "w:commentRangeStart" | "w:commentRangeEnd"
                if self.options.track_changes != TrackChanges::All =>
            {
                self.emit(output, vec![]);
            }
            "w:commentRangeStart" if self.options.track_changes == TrackChanges::All => {
                self.comment_start(element, output);
            }
            "w:commentRangeEnd" if self.options.track_changes == TrackChanges::All => {
                if let Some(id) = element.attr("w:id") {
                    let attr = Attr {
                        classes: vec!["comment-end".to_owned()],
                        key_values: vec![("comment-id".to_owned(), id.to_owned())],
                        ..Attr::empty()
                    };
                    self.emit(output, vec![Inline::Span(attr, vec![])]);
                }
            }
            _ => {}
        }
    }

    fn revision(&mut self, element: &Element, inserted: bool, output: &mut Vec<Inline>) {
        if element.attr("w:id").is_none() || element.attr("w:author").is_none() {
            return;
        }
        let is_shown = match self.options.track_changes {
            TrackChanges::Accept => inserted,
            TrackChanges::Reject => !inserted,
            TrackChanges::All => true,
        };
        let mut content = Vec::new();
        if is_shown {
            // A field and a revision do not see each other's marks.
            let fields = std::mem::take(&mut self.fields);
            let outer = std::mem::replace(&mut self.in_revision, true);
            content = self.settled_children(element);
            self.in_revision = outer;
            self.fields = fields;
        }
        if self.options.track_changes == TrackChanges::All {
            let class = if inserted { "insertion" } else { "deletion" };
            content = stack(vec![Wrapper::Span(revision_attr(class, element))], content);
        }
        self.emit(output, content);
    }

    fn comment_start(&mut self, element: &Element, output: &mut Vec<Inline>) {
        let parts = self.parts;
        let Some(id) = element.attr("w:id") else {
            return;
        };
        let Some((id, comment)) = parts.comments.get_key_value(id) else {
            return;
        };
        let mut attr = Attr {
            classes: vec!["comment-start".to_owned()],
            key_values: vec![("comment-id".to_owned(), id.to_owned())],
            ..Attr::empty()
        };
        // Pandoc takes a comment without an author for no comment, and never
        // finishes one that contains itself.
        let Some(author) = comment.attr("w:author") else {
            return;
        };
        if self.open_comments.contains(&id.as_str()) {
            return;
        }
        attr.key_values
            .push(("author".to_owned(), author.to_owned()));
        if let Some(date) = comment.attr("w:date") {
            attr.key_values.push(("date".to_owned(), date.to_owned()));
        }
        if !self.may_expand(comment) {
            return;
        }
        self.open_comments.push(id);
        let (content, is_simplified) = self
            .apart(|converter| converter.comment_body(&blocks::unwrap_content_controls(comment)));
        self.open_comments.pop();
        if is_simplified {
            self.simplified_comments.insert(id);
        }
        self.emit(output, vec![Inline::Span(attr, content)]);
    }

    /// Count a note or comment that is about to be read. The text can refer to
    /// one any number of times, so what they add up to needs a limit.
    fn may_expand(&mut self, part: &Element) -> bool {
        let mut waiting = vec![part];
        while let Some(element) = waiting.pop() {
            let mut nodes = 1;
            for child in &element.children {
                if let Node::Text(text) = child {
                    nodes += 2 * text.split_ascii_whitespace().count();
                    self.expansion_bytes_left =
                        self.expansion_bytes_left.saturating_sub(text.len());
                }
            }
            self.expansion_left = self.expansion_left.saturating_sub(nodes);
            if self.expansion_left == 0 || self.expansion_bytes_left == 0 {
                self.expansion_left = 0;
                return false;
            }
            waiting.extend(element.elements());
        }
        true
    }

    /// Read text that is not part of the paragraph around it.
    fn apart<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> T {
        let fields = std::mem::take(&mut self.fields);
        let merged = self.merged_paragraph.take();
        let in_revision = std::mem::replace(&mut self.in_revision, false);
        let content = read(self);
        self.in_revision = in_revision;
        self.merged_paragraph = merged;
        self.fields = fields;
        content
    }

    fn hyperlink_target(&self, element: &Element) -> Target {
        let mut url = element
            .attr("r:id")
            .and_then(|id| {
                self.note_relationships
                    .unwrap_or(&self.parts.relationships)
                    .get(id)
            })
            .map(|relationship| relationship.target.clone())
            .unwrap_or_default();
        if let Some(anchor) = element.attr("w:anchor") {
            url.push('#');
            url.push_str(anchor);
        }
        Target {
            url,
            title: element.attr("w:tooltip").unwrap_or_default().to_owned(),
        }
    }

    fn run(&mut self, run: &Element, output: &mut Vec<Inline>) {
        for (reference, notes) in [
            ("w:footnoteReference", &self.parts.footnotes),
            ("w:endnoteReference", &self.parts.endnotes),
        ] {
            if let Some(id) = run.child(reference).and_then(|note| note.attr("w:id")) {
                let blocks = self.note(notes, id);
                self.emit(output, vec![Inline::Note(blocks)]);
                return;
            }
        }
        let is_picture =
            |child: &&Element| matches!(child.name.as_str(), "w:drawing" | "w:pict" | "w:object");
        if run.elements().any(|child| is_picture(&child)) {
            for picture in run.elements().filter(is_picture) {
                if let Some(image) = self.picture(picture) {
                    self.emit(output, vec![image]);
                }
            }
            return;
        }
        if let Some(alternatives) = run.child("mc:AlternateContent") {
            if let Some(fallback) = alternatives.child("mc:Fallback") {
                self.run(fallback, output);
            }
            return;
        }
        self.text_run(run, output);
    }

    fn text_run(&mut self, run: &Element, output: &mut Vec<Inline>) {
        let properties = run.child("w:rPr");
        let font = properties
            .and_then(|properties| properties.child("w:rFonts"))
            .and_then(|fonts| fonts.attr("w:ascii").or_else(|| fonts.attr("w:hAnsi")));
        let style = properties.and_then(|properties| properties.child_val("w:rStyle"));
        let is_code = style.is_some_and(|id| {
            let mut names = self.parts.styles.character_names(id);
            names.any(|name| name.eq_ignore_ascii_case(VERBATIM_STYLE))
        });
        let mut content = Vec::new();
        let mut code = String::new();
        let mut has_text = false;
        let mut is_field = false;
        for child in run.elements() {
            is_field |= matches!(child.name.as_str(), "w:fldChar" | "w:instrText");
            match child.name.as_str() {
                "w:fldChar" => {
                    if has_text || !content.is_empty() || !code.is_empty() {
                        self.styled_text(properties, is_code, &mut content, &mut code, output);
                    }
                    has_text = false;
                    self.field_mark(child.attr("w:fldCharType"), output);
                }
                "w:instrText" => self.field_instruction(&child.text()),
                name => {
                    let piece = run_text(name, child, font);
                    if is_code {
                        has_text |= name == "w:t";
                        code.push_str(&piece);
                    } else if name == "w:br" {
                        inlines::push(&mut content, Inline::LineBreak);
                    } else {
                        has_text |= name == "w:t";
                        let piece = text(&piece);
                        if content.is_empty() {
                            content = piece;
                        } else {
                            extend(&mut content, piece);
                        }
                    }
                }
            }
        }
        if has_text || !content.is_empty() || !code.is_empty() {
            self.styled_text(properties, is_code, &mut content, &mut code, output);
        } else if !is_field {
            let name = style.and_then(|id| self.parts.styles.character_name(id));
            let shown = name.filter(|_| self.options.styles);
            let marker = shown.map(|name| Inline::Span(custom_style_attr(name), Vec::new()));
            self.emit(output, marker.into_iter().collect());
        }
    }

    fn styled_text(
        &mut self,
        properties: Option<&Element>,
        is_code: bool,
        content: &mut Vec<Inline>,
        code: &mut String,
        output: &mut Vec<Inline>,
    ) {
        let mut wrappers = self.run_wrappers(properties);
        if is_code {
            wrappers.retain(|wrapper| matches!(wrapper, Wrapper::Superscript | Wrapper::Subscript));
            let code = Inline::Code(Attr::empty(), std::mem::take(code));
            self.emit(output, stack(wrappers, vec![code]));
            return;
        }
        self.emit(output, stack_open(wrappers, std::mem::take(content)));
    }

    fn run_wrappers(&self, properties: Option<&Element>) -> Vec<Wrapper> {
        let style = self
            .parts
            .styles
            .run_style(properties, !self.options.styles);
        let is_on = |value: Option<bool>| value == Some(true);
        let right_to_left = is_on(style.right_to_left);
        let mut wrappers = Vec::new();
        if self.options.styles
            && let Some(name) = properties
                .and_then(|properties| properties.child_val("w:rStyle"))
                .and_then(|id| self.parts.styles.character_name(id))
        {
            wrappers.push(Wrapper::Span(custom_style_attr(name)));
        }
        let (italic, bold) = if right_to_left {
            (style.italic_complex, style.bold_complex)
        } else {
            (style.italic, style.bold)
        };
        if is_on(italic) {
            wrappers.push(Wrapper::Emph);
        }
        if is_on(bold) {
            wrappers.push(Wrapper::Strong);
        }
        if is_on(style.highlight) {
            wrappers.push(Wrapper::Span(Attr {
                classes: vec!["mark".to_owned()],
                ..Attr::empty()
            }));
        }
        if is_on(style.small_caps) {
            wrappers.push(Wrapper::SmallCaps);
        }
        if is_on(style.strike) {
            wrappers.push(Wrapper::Strikeout);
        }
        if right_to_left {
            wrappers.push(Wrapper::Span(Attr {
                key_values: vec![("dir".to_owned(), "rtl".to_owned())],
                ..Attr::empty()
            }));
        }
        match style.vertical {
            Some(VerticalAlign::Superscript) => wrappers.push(Wrapper::Superscript),
            Some(VerticalAlign::Subscript) => wrappers.push(Wrapper::Subscript),
            Some(VerticalAlign::Baseline) | None => {}
        }
        if is_on(style.underline) {
            wrappers.push(Wrapper::Underline);
        }
        wrappers
    }

    /// The literal text of a source code paragraph.
    fn code_text(&mut self, children: &[&Element]) -> String {
        let mut code = String::new();
        for child in children {
            match child.name.as_str() {
                "w:r" => {
                    for piece in child.elements() {
                        code.push_str(&run_text(&piece.name, piece, None));
                    }
                }
                "w:hyperlink" | "w:smartTag" => {
                    let children = child.elements().collect::<Vec<_>>();
                    code.push_str(&self.code_text(&children));
                }

                _ => {}
            }
        }
        code
    }

    fn note(&mut self, notes: &'a Notes, id: &str) -> Vec<Block> {
        let Some(note) = notes.entries.get(id) else {
            return vec![];
        };
        // A note that refers to itself must not be followed again.
        if self.in_note {
            return vec![];
        }
        if !self.may_expand(note) {
            return vec![];
        }
        self.in_note = true;
        self.note_relationships = Some(&notes.relationships);
        let blocks =
            self.apart(|converter| converter.note_body(&blocks::unwrap_content_controls(note)));
        self.note_relationships = None;
        self.in_note = false;
        blocks
    }

    /// Whether a paragraph draws Word's horizontal line and holds nothing else.
    fn is_horizontal_rule(paragraph: &Element) -> bool {
        let mut element = paragraph;
        for name in ["w:r", "w:pict", "v:rect"] {
            let mut children = element.elements();
            match (children.next(), children.next()) {
                (Some(child), None) if child.name == name => element = child,
                _ => return false,
            }
        }
        true
    }

    fn picture(&mut self, picture: &Element) -> Option<Inline> {
        let relationships = self.note_relationships.unwrap_or(&self.parts.relationships);
        let drawing = picture.name == "w:drawing";
        let id = if drawing {
            // An SVG picture has a PNG copy for programs that cannot show it.
            picture
                .descendant("asvg:svgBlip")
                .and_then(|picture| picture.attr("r:embed"))
                .or_else(|| picture.descendant("a:blip")?.attr("r:embed"))?
        } else {
            picture.descendant("v:imagedata")?.attr("r:id")?
        };
        let relationship = relationships.get(id).filter(|found| !found.external)?;
        let logical_path = relationship.target.clone();
        // A picture is in the package or nowhere: its address never leads out.
        let member = resolve_target(&self.parts.directory, &logical_path)
            .filter(|member| self.parts.members.contains(member))?;
        self.images.push(EmbeddedImage {
            member,
            logical_path: logical_path.clone(),
        });
        let mut attr = Attr::empty();
        let mut title = String::new();
        let mut description = Vec::new();
        if drawing {
            if let Some(extent) = picture.descendant("wp:extent") {
                for (name, key) in [("cx", "width"), ("cy", "height")] {
                    if let Some(size) = image_size(extent.attr(name)) {
                        attr.key_values.push((key.to_owned(), size));
                    }
                }
            }
            if let Some(properties) = picture.descendant("wp:docPr") {
                title = properties.attr("title").unwrap_or_default().to_owned();
                description = text(properties.attr("descr").unwrap_or_default());
            }
        }
        Some(Inline::Image(
            attr,
            description,
            Target {
                url: logical_path,
                title,
            },
        ))
    }

    fn generated_identifier(&mut self, content: &[Inline]) -> String {
        let slug = inline_list_to_identifier(self.options.identifiers, content);
        let base = if slug.is_empty() { "section" } else { &slug };
        self.used_identifiers.unique(base)
    }

    /// Name a heading after its text and point its bookmarks at that name.
    fn identify_heading(&mut self, attr: &mut Attr, content: &mut Vec<Inline>) {
        let mut anchors = Vec::new();
        content.retain(|inline| match inline {
            Inline::Span(attr, inner) if is_anchor(attr) && inner.is_empty() => {
                self.used_identifiers.remove(&attr.identifier);
                anchors.push(attr.identifier.clone());
                false
            }
            _ => true,
        });
        attr.identifier = self.generated_identifier(content);
        for anchor in anchors {
            for name in self.anchor_names.remove(&anchor).unwrap_or_default() {
                // A later bookmark with the same name can lead elsewhere.
                if self.anchors.get(&name) == Some(&anchor) {
                    self.add_anchor(&name, &attr.identifier);
                }
            }
        }
    }

    fn add_anchor(&mut self, name: &str, identifier: &str) {
        self.anchors.insert(name.to_owned(), identifier.to_owned());
        self.anchor_names
            .entry(identifier.to_owned())
            .or_default()
            .push(name.to_owned());
    }

    /// Follow links to where their bookmarks ended up, then drop the anchors
    /// that nothing links to.
    fn resolve_anchors(&self, blocks: &mut [Block]) {
        let mut targets = HashSet::new();
        for_each_inline_list(blocks, &mut |inlines| {
            for inline in inlines {
                if let Inline::Link(_, _, target) = inline
                    && let Some(name) = target.url.strip_prefix('#')
                {
                    let resolved = self.anchors.get(name).map_or(name, String::as_str);
                    targets.insert(resolved.to_owned());
                    target.url = format!("#{resolved}");
                }
            }
        });
        let is_unused = |attr: &Attr| is_anchor(attr) && !targets.contains(&attr.identifier);
        for_each_inline_list(blocks, &mut |inlines| {
            let has_unused = inlines
                .iter()
                .any(|inline| matches!(inline, Inline::Span(attr, _) if is_unused(attr)));
            if !has_unused {
                return;
            }
            for inline in std::mem::take(inlines) {
                match inline {
                    Inline::Span(attr, inner) if is_unused(&attr) => inlines.extend(inner),
                    other => inlines.push(other),
                }
            }
        });
    }
}

/// Part of a paragraph that shows nothing but white space.
fn is_blank_part(part: &Element) -> bool {
    match part.name.as_str() {
        "w:pPr" | "w:proofErr" => true,
        "w:r" => part.elements().all(|child| match child.name.as_str() {
            "w:t" => child.text().chars().all(|character| character == ' '),
            "w:rPr" | "w:lastRenderedPageBreak" => true,
            _ => false,
        }),
        _ => false,
    }
}

/// Text for one child of a run; empty for anything that is not text.
pub(super) fn run_text(name: &str, element: &Element, font: Option<&str>) -> String {
    match name {
        "w:t" | "w:delText" => symbol_text(&element.text(), font),
        "w:tab" => "\t".to_owned(),
        "w:br" => "\n".to_owned(),
        "w:noBreakHyphen" => "\u{2011}".to_owned(),
        "w:softHyphen" => "\u{ad}".to_owned(),
        "w:sym" => element
            .attr("w:char")
            .and_then(|code| u32::from_str_radix(code, 16).ok())
            .and_then(|code| {
                element.attr("w:font").and_then(|font| {
                    symbols::character(font, code).or_else(|| char::from_u32(code))
                })
            })
            .map(String::from)
            .unwrap_or_default(),
        _ => String::new(),
    }
}
