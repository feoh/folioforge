//! FictionBook 2 output writer.
use crate::layout::blocks::is_uri;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::xml_doc::{
    blocks_to_inlines, list_marker, quotation_marks, section_parts, sections, simple_table,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use folio_core::model::{
    Alignment, Block, DiagnosticCode, Document, Inline, MathType, MediaAsset, MetaValue, Table,
    Target,
};
use folio_core::resource::{ConversionContext, ResolvedResource};
use quick_xml::events::Event;
use std::collections::HashMap;

pub struct Fb2Writer;

impl Writer for Fb2Writer {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut writer = Fb2 {
            document,
            context,
            image_targets: Vec::new(),
            assets: HashMap::new(),
            image_problems: Vec::new(),
            notes: Vec::new(),
            list_marker: String::new(),
            caption: String::new(),
            nested: false,
            in_note: false,
        };
        let book = writer.book()?;
        let mut output = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        book.write(&mut output);
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|e| error(format!("failed writing output: {e}")))
    }
}

fn error(message: impl Into<String>) -> FormatError {
    FormatError::new("fb2", message)
}

enum Node {
    Element(Element),
    Text(String),
}

struct Element {
    name: String,
    attributes: Vec<(String, String)>,
    children: Vec<Node>,
}

impl Element {
    fn new(name: &str, children: Vec<Node>) -> Self {
        Self {
            name: name.into(),
            attributes: Vec::new(),
            children,
        }
    }

    fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.attributes.push((name.into(), value.into()));
        self
    }

    fn write(&self, output: &mut String) {
        output.push('<');
        output.push_str(&self.name);
        for (name, value) in &self.attributes {
            output.push(' ');
            output.push_str(name);
            output.push_str("=\"");
            escape(value, output);
            output.push('"');
        }
        if self.children.is_empty() {
            output.push_str(" />");
            return;
        }
        output.push('>');
        for child in &self.children {
            match child {
                Node::Element(element) => element.write(output),
                Node::Text(text) => escape(text, output),
            }
        }
        output.push_str("</");
        output.push_str(&self.name);
        output.push('>');
    }
}

fn escape(text: &str, output: &mut String) {
    for character in crate::xml_doc::escape(text).chars() {
        match character {
            '\'' => output.push_str("&#39;"),
            other => output.push(other),
        }
    }
}

fn element(name: &str, children: Vec<Node>) -> Node {
    Node::Element(Element::new(name, children))
}

fn text(text: impl Into<String>) -> Node {
    Node::Text(text.into())
}

fn empty_line() -> Node {
    element("empty-line", Vec::new())
}

struct Fb2<'a> {
    document: &'a Document,
    context: &'a mut ConversionContext,
    /// Target of every image so far; `imageN` names the Nth one.
    image_targets: Vec<String>,
    /// The images, or why they are unavailable.
    assets: HashMap<String, Result<MediaAsset, String>>,
    notes: Vec<Vec<Node>>,
    /// Warnings about images, in the order of the document.
    image_problems: Vec<String>,
    /// Markers of the enclosing list items, repeated before each inner item.
    list_marker: String,
    /// Caption of the outermost enclosing figure.
    caption: String,
    /// Something other than divs surrounds the current block, where no
    /// section can start.
    nested: bool,
    in_note: bool,
}

impl Fb2<'_> {
    fn book(&mut self) -> Result<Element, FormatError> {
        let description = self.description()?;
        let title = crate::template::line_field(self.document, "title");
        let mut body = vec![element("title", vec![element("p", self.inlines(&title)?)])];
        let content = sections(&self.document.blocks).map_err(error)?;
        let start = content
            .iter()
            .position(|block| section_parts(block).is_some())
            .unwrap_or(content.len());
        if start > 0 {
            body.push(element("section", self.blocks(&content[..start])?));
        }
        body.extend(self.blocks(&content[start..])?);
        let mut children = vec![description, element("body", body)];
        if !self.notes.is_empty() {
            let notes = std::mem::take(&mut self.notes)
                .into_iter()
                .enumerate()
                .map(|(index, mut content)| {
                    let number = (index + 1).to_string();
                    let title = element("title", vec![element("p", vec![text(number.as_str())])]);
                    content.insert(0, title);
                    Node::Element(Element::new("section", content).with("id", format!("n{number}")))
                })
                .collect();
            children.push(Node::Element(
                Element::new("body", notes).with("name", "notes"),
            ));
        }
        // Pandoc gets the images last to first.
        for problem in std::mem::take(&mut self.image_problems).into_iter().rev() {
            self.context
                .warn(DiagnosticCode::ResourceNotFound, problem, None);
        }
        for (index, target) in self.image_targets.iter().enumerate().rev() {
            if let Some(Ok(asset)) = self.assets.get(target)
                && embeds(target, asset)
            {
                let media_type = asset
                    .media_type
                    .as_deref()
                    .unwrap_or("application/octet-stream");
                children.push(Node::Element(
                    Element::new("binary", vec![text(STANDARD.encode(asset.bytes.as_ref()))])
                        .with("id", format!("image{}", index + 1))
                        .with("content-type", media_type),
                ));
            }
        }
        Ok(Element::new("FictionBook", children)
            .with("xmlns", "http://www.gribuser.ru/xml/fictionbook/2.0")
            .with("xmlns:l", "http://www.w3.org/1999/xlink"))
    }

    fn metadata_inlines(&self, name: &str) -> Vec<Inline> {
        match self.document.metadata.get(name) {
            Some(MetaValue::Inlines(inlines)) => inlines.clone(),
            Some(MetaValue::String(value)) => vec![Inline::Str(value.clone())],
            Some(MetaValue::Blocks(blocks)) => blocks_to_inlines(blocks),
            _ => Vec::new(),
        }
    }

    fn description(&mut self) -> Result<Node, FormatError> {
        let genre = match self.document.metadata.get("genre") {
            Some(MetaValue::Inlines(_) | MetaValue::String(_)) => {
                plain(&self.metadata_inlines("genre"))
            }
            _ => "unrecognised".into(),
        };
        let mut info = vec![element("genre", vec![text(genre)])];
        let authors = crate::html::page::author_lines(self.document);
        info.extend(authors.iter().map(|author| author_element(&plain(author))));
        let title = crate::template::line_field(self.document, "title");
        if !title.is_empty() {
            info.push(element("book-title", self.inlines(&title)?));
        }
        if let Some(MetaValue::Blocks(blocks)) = self.document.metadata.get("abstract") {
            info.push(element("annotation", self.blocks(blocks)?));
        }
        let date = crate::template::line_field(self.document, "date");
        if !date.is_empty() {
            info.push(element("date", self.inlines(&date)?));
        }
        let cover = plain(&self.metadata_inlines("cover-image"));
        if !cover.is_empty() {
            let target = Target {
                url: cover,
                title: String::new(),
            };
            info.push(element(
                "coverpage",
                vec![self.image("inlineImageType", &[], &target, true)],
            ));
        }
        let language = plain(&self.metadata_inlines("lang"));
        if let Some(language) = language.split('-').next().filter(|name| !name.is_empty()) {
            info.push(element("lang", vec![text(language)]));
        }
        Ok(element(
            "description",
            vec![
                element("title-info", info),
                element(
                    "document-info",
                    vec![element("program-used", vec![text("pandoc")])],
                ),
            ],
        ))
    }

    /// One paragraph for each line of a title.
    fn title_paragraphs(&mut self, title: &[Inline]) -> Result<Vec<Node>, FormatError> {
        if title.is_empty() {
            return Ok(vec![element("p", Vec::new())]);
        }
        split_at(title, |inline| *inline == Inline::LineBreak)
            .into_iter()
            .map(|line| Ok(element("p", self.inlines(line)?)))
            .collect()
    }

    fn blocks(&mut self, blocks: &[Block]) -> Result<Vec<Node>, FormatError> {
        let mut output = Vec::new();
        for block in blocks {
            output.extend(self.block(block)?);
        }
        Ok(output)
    }

    fn block(&mut self, block: &Block) -> Result<Vec<Node>, FormatError> {
        let outer = self.nested;
        self.nested |= !matches!(block, Block::Div(..));
        let output = self.block_contents(block);
        self.nested = outer;
        output
    }

    fn block_contents(&mut self, block: &Block) -> Result<Vec<Node>, FormatError> {
        Ok(match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                if let [Inline::Image(_, alternate, target)] = inlines.as_slice() {
                    return Ok(vec![self.image("imageType", alternate, target, false)]);
                }
                let content = self.inlines(inlines)?;
                match (block, inlines.as_slice()) {
                    (Block::Plain(_), _) | (_, [Inline::Math(MathType::DisplayMath, _)]) => content,
                    _ => vec![element("p", content)],
                }
            }
            Block::CodeBlock(_, code) => {
                let mut lines = vec![empty_line()];
                lines.extend(
                    code.split_terminator('\n')
                        .map(|line| element("p", vec![element("code", vec![text(line)])])),
                );
                lines.push(empty_line());
                lines
            }
            Block::RawBlock(format, markup) => {
                if format.eq_ignore_ascii_case("fb2") {
                    parse_markup(markup)?
                } else {
                    Vec::new()
                }
            }
            Block::Div(_, children) => match section_parts(block).filter(|_| !self.nested) {
                Some((section, _, _, title, content)) => {
                    let mut children = Vec::new();
                    if !title.is_empty() {
                        children.push(element("title", self.title_paragraphs(title)?));
                    }
                    children.extend(self.blocks(content)?);
                    let mut element = Element::new("section", children);
                    if !section.identifier.is_empty() {
                        element = element.with("id", crate::xml_doc::xml_id(&section.identifier));
                    }
                    vec![Node::Element(element)]
                }
                None => self.blocks(children)?,
            },
            Block::BlockQuote(children) => vec![element("cite", self.blocks(children)?)],
            Block::LineBlock(lines) => {
                let mut stanzas = Vec::new();
                for stanza in split_at(lines, Vec::is_empty) {
                    let mut verses = Vec::new();
                    for line in stanza {
                        verses.push(element("v", self.inlines(line)?));
                    }
                    stanzas.push(element("stanza", verses));
                }
                vec![element("poem", stanzas)]
            }
            Block::OrderedList(style, items) => {
                self.list(items, |index| list_marker(style, index))?
            }
            Block::BulletList(items) => self.list(items, |_| "•".into())?,
            Block::DefinitionList(items) => {
                let mut output = Vec::new();
                for (term, definitions) in items {
                    let mut blocks = Vec::new();
                    for definition in definitions {
                        let mut definition = definition.clone();
                        definition
                            .iter_mut()
                            .for_each(|block| indent(block, DEFINITION_INDENT));
                        blocks.append(&mut spaced(definition));
                    }
                    let definition_output = self.blocks(&blocks)?;
                    let term = element("strong", self.inlines(term)?);
                    output.push(element("p", vec![term]));
                    output.extend(definition_output);
                }
                output
            }
            // Only headings that open a section are written.
            Block::Header(..) => Vec::new(),
            Block::HorizontalRule => vec![empty_line()],
            Block::Table(table) => self.table(table)?,
            Block::Figure(_, caption, content) => {
                // Images without alternate text are described by the caption.
                let outer = self.caption.clone();
                if self.caption.is_empty() {
                    self.caption = plain(&blocks_to_inlines(&caption.long));
                }
                let content = self.blocks(content)?;
                self.caption = outer;
                content
            }
        })
    }

    /// List items are paragraphs that start with their markers.
    fn list(
        &mut self,
        items: &[Vec<Block>],
        marker: impl Fn(usize) -> String,
    ) -> Result<Vec<Node>, FormatError> {
        let outer = self.list_marker.clone();
        let mut output = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let prefix = format!("{outer}{}{NO_BREAK_SPACE}", marker(index));
            let margin = NO_BREAK_SPACE.repeat(prefix.chars().count());
            let mut blocks = item.clone();
            for (index, block) in blocks.iter_mut().enumerate() {
                indent(block, if index == 0 { &prefix } else { &margin });
            }
            self.list_marker = prefix;
            output.extend(self.blocks(&spaced(blocks))?);
        }
        self.list_marker = outer;
        Ok(output)
    }

    fn table(&mut self, table: &Table) -> Result<Vec<Node>, FormatError> {
        let grid = simple_table(table).map_err(error)?;
        let mut rows = Vec::new();
        for (tag, row) in grid
            .header
            .iter()
            .map(|row| ("th", row))
            .chain(grid.rows.iter().map(|row| ("td", row)))
            .filter(|(tag, row)| {
                let is_empty = row.iter().all(|cell| cell.is_empty());
                // Without columns no cell is left. A body row that had none
                // to begin with stays.
                !(table.columns.is_empty() && is_empty && (*tag == "th" || !row.is_empty()))
            })
        {
            let mut cells = Vec::new();
            for (cell, column) in row.iter().zip(&table.columns) {
                let alignment = match column.alignment {
                    Alignment::Default | Alignment::Left => "left",
                    Alignment::Center => "center",
                    Alignment::Right => "right",
                };
                cells.push(Node::Element(
                    Element::new(tag, self.blocks(cell)?).with("align", alignment),
                ));
            }
            rows.push(element("tr", cells));
        }
        let caption = self.inlines(&blocks_to_inlines(&table.caption.long))?;
        Ok(vec![
            element("table", rows),
            element("p", vec![element("emphasis", caption)]),
        ])
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Result<Vec<Node>, FormatError> {
        let mut output = Vec::new();
        for inline in inlines {
            self.inline(inline, &mut output)?;
        }
        Ok(output)
    }

    fn inline(&mut self, inline: &Inline, output: &mut Vec<Node>) -> Result<(), FormatError> {
        let node = match inline {
            Inline::Str(value) => text(value.as_str()),
            Inline::Space => text(" "),
            Inline::SoftBreak | Inline::LineBreak => text("\n"),
            Inline::Emph(children) => element("emphasis", self.inlines(children)?),
            Inline::Strong(children) => element("strong", self.inlines(children)?),
            Inline::Underline(children) => element("underline", self.inlines(children)?),
            Inline::Strikeout(children) => element("strikethrough", self.inlines(children)?),
            Inline::Superscript(children) => element("sup", self.inlines(children)?),
            Inline::Subscript(children) => element("sub", self.inlines(children)?),
            Inline::Code(_, code) => element("code", vec![text(code.as_str())]),
            Inline::Math(MathType::InlineMath | MathType::DisplayMath, source) => {
                element("code", vec![text(source.as_str())])
            }
            Inline::SmallCaps(children) => {
                let mut children = children.clone();
                capitalize(&mut children);
                output.extend(self.inlines(&children)?);
                return Ok(());
            }
            Inline::Quoted(kind, children) => {
                let (open, close) = quotation_marks(*kind);
                output.push(text(open));
                output.extend(self.inlines(children)?);
                text(close)
            }
            Inline::Cite(_, children) | Inline::Span(_, children) => {
                output.extend(self.inlines(children)?);
                return Ok(());
            }
            Inline::RawInline(..) => return Ok(()),
            Inline::Link(_, children, target) => {
                let url = match target.url.strip_prefix('#') {
                    Some(fragment) => format!("#{}", crate::xml_doc::xml_id(fragment)),
                    None => target.url.clone(),
                };
                Node::Element(Element::new("a", self.inlines(children)?).with("l:href", url))
            }
            Inline::Image(_, alternate, target) => {
                self.image("inlineImageType", alternate, target, false)
            }
            Inline::Note(blocks) => {
                let index = self.notes.len();
                let outer = std::mem::replace(&mut self.in_note, true);
                let content = self.blocks(blocks)?;
                self.in_note = outer;
                // Pandoc numbers a note inside a note like the outer one,
                // which then takes its place.
                self.notes.truncate(index);
                self.notes.push(content);
                let number = index + 1;
                Node::Element(
                    Element::new("a", vec![text(format!("[{number}]"))])
                        .with("l:href", format!("#n{number}"))
                        .with("type", "note"),
                )
            }
        };
        output.push(node);
        Ok(())
    }

    /// An image element, or the alternate text if the image is unavailable.
    /// Notes keep the element in either case, as in Pandoc's output.
    fn image(
        &mut self,
        kind: &str,
        alternate: &[Inline],
        target: &Target,
        keep_missing: bool,
    ) -> Node {
        self.image_targets.push(target.url.clone());
        let number = self.image_targets.len();
        if !self.assets.contains_key(&target.url) {
            let asset = match self.context.resolve(&target.url) {
                Ok(ResolvedResource::Embedded { asset, .. }) => Ok(asset),
                Ok(ResolvedResource::Remote(_)) => {
                    Err("remote resources are not fetched".to_owned())
                }
                Err(error) => Err(error.message),
            };
            let asset = asset.or_else(|reason| self.stored_asset(&target.url).ok_or(reason));
            self.assets.insert(target.url.clone(), asset);
        }
        let problem = match &self.assets[&target.url] {
            // Pandoc says nothing about broken data in the document itself.
            _ if target.url.starts_with("data:") => None,
            Err(reason) => Some(format!("Could not fetch resource {}: {reason}", target.url)),
            Ok(asset) if asset.media_type.is_none() => {
                Some(format!("Could not determine mime type for {}", target.url))
            }
            Ok(_) => None,
        };
        self.image_problems.extend(problem);
        let alternate = alternate_text(alternate, &self.caption);
        let embedded = matches!(
            self.assets.get(&target.url),
            Some(Ok(asset)) if embeds(&target.url, asset)
        );
        if !keep_missing && !self.in_note && !embedded {
            return if kind == "imageType" {
                element("p", vec![text(alternate)])
            } else {
                text(alternate)
            };
        }
        let mut image = Element::new("image", Vec::new())
            .with("l:href", format!("#image{number}"))
            .with("l:type", kind)
            .with("alt", alternate);
        if kind == "imageType" && !target.title.is_empty() {
            image = image.with("title", target.title.as_str());
        }
        Node::Element(image)
    }

    /// Media that came with the document, such as from a package.
    fn stored_asset(&self, url: &str) -> Option<MediaAsset> {
        let path = url.trim_start_matches('#');
        self.document
            .media_references
            .iter()
            .find(|reference| reference.logical_path == path)
            .and_then(|reference| self.document.media.get(&reference.digest))
            .cloned()
    }
}

const NO_BREAK_SPACE: &str = "\u{a0}";
const DEFINITION_INDENT: &str = "\u{a0}\u{a0}\u{a0}\u{a0}";

/// Put `prefix` before the text of a block, or before each line of code.
fn indent(block: &mut Block, prefix: &str) {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => {
            inlines.insert(0, Inline::Str(prefix.to_owned()));
        }
        Block::CodeBlock(_, code) => {
            *code = code
                .split_terminator('\n')
                .map(|line| format!("{prefix}{line}\n"))
                .collect();
        }
        Block::BlockQuote(children) => children
            .iter_mut()
            .for_each(|child| indent(child, DEFINITION_INDENT)),
        _ => {}
    }
}

/// Make bare text a paragraph and leave space after real paragraphs.
fn spaced(blocks: Vec<Block>) -> Vec<Block> {
    let mut output = Vec::with_capacity(blocks.len());
    for block in blocks {
        match block {
            Block::Plain(inlines) => output.push(Block::Para(inlines)),
            Block::Para(_) => output.extend([block, Block::HorizontalRule]),
            other => output.push(other),
        }
    }
    output
}

/// Pieces between separators; one trailing separator does not start a piece.
fn split_at<T>(items: &[T], is_separator: impl Fn(&T) -> bool) -> Vec<&[T]> {
    let mut pieces: Vec<&[T]> = items.split(is_separator).collect();
    if pieces.last().is_some_and(|piece| piece.is_empty()) {
        pieces.pop();
    }
    pieces
}

fn author_element(name: &str) -> Node {
    let (addresses, names): (Vec<&str>, Vec<&str>) =
        name.split_whitespace().partition(|word| word.contains('@'));
    let part = |name: &str, value: String| element(name, vec![text(value)]);
    let mut children = match names.as_slice() {
        [] => Vec::new(),
        [nickname] => vec![part("nickname", (*nickname).into())],
        [first, last] => vec![
            part("first-name", (*first).into()),
            part("last-name", (*last).into()),
        ],
        [first, middle @ .., last] => vec![
            part("first-name", (*first).into()),
            part("middle-name", middle.concat()),
            part("last-name", (*last).into()),
        ],
    };
    if let Some(address) = addresses.first() {
        children.push(part("email", (*address).into()));
    }
    element("author", children)
}

/// A `data:` link that is a URI as it stands is embedded only as base64 PNG or
/// JPEG. Any other link is embedded if its type is known.
fn embeds(url: &str, asset: &MediaAsset) -> bool {
    if asset.media_type.is_none() {
        return false;
    }
    if !url.starts_with("data:") || !is_uri(url) {
        return true;
    }
    url.split(',')
        .next()
        .is_some_and(|header| header.ends_with(";base64"))
        && matches!(
            asset.media_type.as_deref(),
            Some("image/jpeg" | "image/png")
        )
}

/// The text of an image's alternate inlines. An image in a figure that has no
/// inlines of its own is described by the caption.
fn alternate_text(alternate: &[Inline], caption: &str) -> String {
    if alternate.is_empty() {
        caption.to_owned()
    } else {
        plain_with_captions(alternate, caption)
    }
}

/// Text of inlines for attributes and names. Links keep their address.
fn plain(inlines: &[Inline]) -> String {
    plain_with_captions(inlines, "")
}

fn plain_with_captions(inlines: &[Inline], caption: &str) -> String {
    let mut output = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(value) | Inline::Code(_, value) | Inline::Math(_, value) => {
                output.push_str(value);
            }
            Inline::Space | Inline::SoftBreak => output.push(' '),
            Inline::LineBreak => output.push('\n'),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Span(_, children) => {
                output.push_str(&plain_with_captions(children, caption));
            }
            Inline::Image(_, children, _) => {
                output.push_str(&alternate_text(children, caption));
            }
            Inline::Link(_, children, target) => {
                output.push_str(&plain_with_captions(children, caption));
                output.push_str(&format!(" <{}>", target.url));
            }
            Inline::Note(_) | Inline::RawInline(..) => {}
        }
    }
    output
}

fn capitalize(inlines: &mut [Inline]) {
    for inline in inlines {
        match inline {
            Inline::Str(value) => *value = value.to_uppercase(),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => capitalize(children),
            Inline::Note(blocks) => blocks.iter_mut().for_each(capitalize_block),
            Inline::Code(..)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(..)
            | Inline::RawInline(..) => {}
        }
    }
}

fn capitalize_block(block: &mut Block) {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
            capitalize(inlines);
        }
        Block::LineBlock(lines) => lines.iter_mut().for_each(|line| capitalize(line)),
        Block::BlockQuote(children) | Block::Div(_, children) | Block::Figure(_, _, children) => {
            children.iter_mut().for_each(capitalize_block);
        }
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter_mut().flatten().for_each(capitalize_block);
        }
        Block::DefinitionList(items) => {
            for (term, definitions) in items {
                capitalize(term);
                definitions.iter_mut().flatten().for_each(capitalize_block);
            }
        }
        Block::Table(_) | Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
    }
}

/// Deepest nesting of raw markup.
const MAX_MARKUP_DEPTH: usize = 512;

/// Raw FictionBook markup, which has to be well-formed to be copied.
fn parse_markup(markup: &str) -> Result<Vec<Node>, FormatError> {
    let invalid = |reason: String| error(format!("invalid XML in raw block: {reason}"));
    let mut reader = quick_xml::Reader::from_str(markup);
    let mut stack = vec![Element::new("", Vec::new())];
    let start = |event: &quick_xml::events::BytesStart<'_>| {
        let mut element = Element::new(&String::from_utf8_lossy(event.name().as_ref()), Vec::new());
        for attribute in event.attributes() {
            let attribute = attribute.map_err(|e| invalid(e.to_string()))?;
            let value = attribute
                .decoded_and_normalized_value(
                    quick_xml::XmlVersion::Implicit1_0,
                    quick_xml::Reader::from_str("").decoder(),
                )
                .map_err(|e| invalid(e.to_string()))?;
            element = element.with(&String::from_utf8_lossy(attribute.key.as_ref()), value);
        }
        Ok::<_, FormatError>(element)
    };
    loop {
        let event = reader.read_event().map_err(|e| invalid(e.to_string()))?;
        let node = match event {
            Event::Start(event) => {
                if stack.len() > MAX_MARKUP_DEPTH {
                    return Err(invalid("nesting is too deep".into()));
                }
                stack.push(start(&event)?);
                continue;
            }
            Event::Empty(event) => Node::Element(start(&event)?),
            Event::End(_) => match stack.pop() {
                Some(element) => Node::Element(element),
                None => return Err(invalid("unexpected end tag".into())),
            },
            Event::Text(value) => text(value.decode().map_err(|e| invalid(e.to_string()))?),
            Event::CData(value) => text(value.decode().map_err(|e| invalid(e.to_string()))?),
            Event::GeneralRef(name) => {
                let name = name.decode().map_err(|e| invalid(e.to_string()))?;
                let value = quick_xml::escape::unescape(&format!("&{name};"))
                    .map_err(|e| invalid(e.to_string()))?
                    .into_owned();
                text(value)
            }
            Event::Eof => break,
            _ => continue,
        };
        if let Some(parent) = stack.last_mut() {
            parent.children.push(node);
        }
    }
    match (stack.pop(), stack.is_empty()) {
        (Some(root), true) => Ok(root.children),
        _ => Err(invalid("missing end tag".into())),
    }
}
