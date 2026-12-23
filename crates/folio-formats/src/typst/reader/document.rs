//! Document blocks and inlines from evaluated content.
use super::eval::{Evaluator, Outcome, fail};
use super::value::{
    Arguments, Content, Element, Function, Horizontal, Length, Node, Unit, Value, content,
};
use crate::tiki::{IdentifierOptions, IdentifierRegistry, Inlines};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColumnSpec, Inline,
    ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType, MediaReference, MediaStore,
    MetaValue, QuoteType, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::collections::{BTreeMap, BTreeSet};

/// Table columns and row spans may cover this many cells in total.
const MAX_TABLE_CELLS: usize = 1_000_000;

pub(super) struct Converter<'a> {
    pub(super) evaluator: Evaluator,
    pub(super) context: &'a mut ConversionContext,
    pub(super) identifier_options: IdentifierOptions,
    pub(super) identifiers: IdentifierRegistry,
    pub(super) labels: BTreeSet<String>,
    pub(super) metadata: BTreeMap<String, MetaValue>,
    /// Paragraphs lose the blanks around them.
    pub(super) trims: bool,
    pub(super) media: MediaStore,
    pub(super) media_references: Vec<MediaReference>,
}

fn attributes(identifier: &str, class: &str, key_values: Vec<(&str, String)>) -> Attr {
    Attr {
        identifier: identifier.to_owned(),
        classes: if class.is_empty() {
            Vec::new()
        } else {
            vec![class.to_owned()]
        },
        key_values: key_values
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    }
}

fn is_parbreak(node: &Node) -> bool {
    matches!(node, Node::Element(element) if element.name == "parbreak")
}

/// Elements that always stand on their own.
fn is_block_element(element: &Element) -> bool {
    match element.name {
        "bibliography" | "block" | "circle" | "columns" | "divider" | "ellipse" | "enum"
        | "figure" | "grid" | "heading" | "line" | "list" | "numbering" | "pagebreak" | "par"
        | "parbreak" | "polygon" | "rect" | "square" | "stack" | "table" | "terms" | "title" => {
            true
        }
        "raw" | "quote" => matches!(element.field("block"), Some(Value::Bool(true))),
        _ => false,
    }
}

/// Elements shown as a styled run of their body.
fn wrapper(name: &str) -> Option<fn(Vec<Inline>) -> Inline> {
    Some(match name {
        "emph" => Inline::Emph,
        "strong" => Inline::Strong,
        "strike" => Inline::Strikeout,
        "underline" => Inline::Underline,
        "smallcaps" => Inline::SmallCaps,
        "sub" => Inline::Subscript,
        "super" => Inline::Superscript,
        "highlight" => |inlines| Inline::Span(attributes("", "mark", Vec::new()), inlines),
        _ => return None,
    })
}

impl Converter<'_> {
    /// Whether a node cannot be part of a paragraph.
    fn is_block(&mut self, node: &Node) -> Outcome<bool> {
        let Node::Element(element) = node else {
            return Ok(false);
        };
        if element.name == "link" || wrapper(element.name).is_some() {
            // A paragraph break at the end of these ends the paragraph.
            if let Some(Value::Content(body)) = element.field("body")
                && body.last().is_some_and(is_parbreak)
            {
                return Ok(true);
            }
        }
        self.is_blocklike(node)
    }

    fn is_blocklike(&mut self, node: &Node) -> Outcome<bool> {
        let Node::Element(element) = node else {
            return Ok(false);
        };
        self.evaluator.spend(1)?;
        if is_block_element(element) {
            return Ok(true);
        }
        if matches!(
            element.name,
            "footnote" | "math.equation" | "quote" | "raw" | "image" | "footnote.entry"
        ) {
            return Ok(false);
        }
        match element.field("body") {
            Some(Value::Content(body)) => self.holds_blocks(body),
            _ => Ok(false),
        }
    }

    /// Whether content is more than one run of inlines.
    fn holds_blocks(&mut self, content: &Content) -> Outcome<bool> {
        let nodes = match content.split_last() {
            Some((last, rest)) if is_parbreak(last) => rest,
            _ => content.as_slice(),
        };
        for node in nodes {
            if self.is_blocklike(node)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn blocks(&mut self, content: &Content) -> Outcome<Vec<Block>> {
        let trims = std::mem::replace(&mut self.trims, true);
        let blocks = self.block_sequence(content);
        self.trims = trims;
        blocks
    }

    /// Blocks whose paragraphs keep the blanks around them, because they end
    /// up inside a wrapper.
    fn wrapped_blocks(&mut self, element: &Element) -> Outcome<Vec<Block>> {
        let trims = std::mem::replace(&mut self.trims, false);
        let blocks = match element.content("body") {
            Some(body) => self.block_sequence(&body),
            None => Ok(Vec::new()),
        };
        self.trims = trims;
        blocks
    }

    fn block_sequence(&mut self, content: &Content) -> Outcome<Vec<Block>> {
        let nodes = content.as_slice();
        let mut blocks = Vec::new();
        let mut start = 0;
        let mut index = 0;
        while index < nodes.len() {
            if !self.is_block(&nodes[index])? {
                index += 1;
                continue;
            }
            let count = blocks.len();
            self.paragraph(&nodes[start..index], &mut blocks)?;
            // A break that does not end a paragraph takes a label as well.
            let ends_paragraph = blocks.len() > count && is_parbreak(&nodes[index]);
            let Node::Element(element) = &nodes[index] else {
                break;
            };
            index += 1;
            let mut label = String::new();
            if !ends_paragraph && let Some(Node::Label(name)) = nodes.get(index) {
                label = name.to_string();
                index += 1;
            }
            self.block(element, &label, &mut blocks)?;
            start = index;
        }
        self.paragraph(&nodes[start..], &mut blocks)?;
        Ok(blocks)
    }

    fn paragraph(&mut self, nodes: &[Node], blocks: &mut Vec<Block>) -> Outcome<()> {
        let mut inlines = self.inlines(nodes)?;
        if self.trims {
            inlines = inlines.trimmed();
        }
        if !inlines.0.is_empty() {
            blocks.push(Block::Para(inlines.0));
        }
        Ok(())
    }

    fn body(&mut self, element: &Element) -> Outcome<Vec<Block>> {
        match element.content("body") {
            Some(body) => self.block_sequence(&body),
            None => Ok(Vec::new()),
        }
    }

    fn block(&mut self, element: &Element, label: &str, output: &mut Vec<Block>) -> Outcome<()> {
        let block = match element.name {
            "parbreak" => return Ok(()),
            "heading" => {
                let level = match element.field("level") {
                    Some(Value::Int(level)) => i64::try_from(*level).unwrap_or(1),
                    _ => 1,
                };
                let body = element
                    .content("body")
                    .unwrap_or_else(|| content(Vec::new()));
                let inlines = self.inlines(&body)?.0;
                let identifier = if label.is_empty() {
                    self.identifiers.register(self.identifier_options, &inlines)
                } else {
                    self.identifiers.reserve(label);
                    label.to_owned()
                };
                Block::Header(level, attributes(&identifier, "", Vec::new()), inlines)
            }
            "quote" => {
                let body = element
                    .content("body")
                    .unwrap_or_else(|| content(Vec::new()));
                let mut blocks = self.blocks(&body)?;
                if let Some(attribution) = element.content("attribution")
                    && !matches!(element.field("attribution"), Some(Value::None))
                {
                    let mut inlines = Inlines::str("—\u{a0}");
                    inlines.append(self.inlines(&attribution)?);
                    blocks.push(Block::Para(inlines.0));
                }
                Block::BlockQuote(blocks)
            }
            "list" => {
                let mut items = Vec::new();
                for item in element.array("children") {
                    items.push(self.item(item)?);
                }
                Block::BulletList(items)
            }
            "enum" => {
                let mut items = Vec::new();
                for item in element.array("children") {
                    items.push(self.item(item)?);
                }
                let start = match element.field("start") {
                    Some(Value::Int(start)) => i64::try_from(*start).unwrap_or(1),
                    _ => 1,
                };
                let (style, delimiter) = numbering_style(element.field("numbering"));
                let attributes = ListAttributes {
                    start,
                    style,
                    delimiter,
                };
                Block::OrderedList(attributes, items)
            }
            "terms" => {
                let mut items = Vec::new();
                for item in element.array("children") {
                    if let Value::Array(pair) = item
                        && let [term, description] = pair.as_slice()
                    {
                        let term = self.inlines(&term.display())?.0;
                        items.push((term, vec![self.blocks(&description.display())?]));
                    } else {
                        break;
                    }
                }
                Block::DefinitionList(items)
            }
            "raw" => {
                let language = element.field("lang").and_then(Value::text);
                let attributes = attributes(label, &language.unwrap_or_default(), Vec::new());
                Block::CodeBlock(attributes, raw_text(element))
            }
            "block" => {
                let blocks = self.body(element)?;
                if label.is_empty() {
                    output.extend(blocks);
                    return Ok(());
                }
                Block::Div(attributes(label, "", Vec::new()), blocks)
            }
            "circle" | "ellipse" | "polygon" | "rect" | "square" => {
                let blocks = self.body(element)?;
                Block::Div(attributes("", element.name, Vec::new()), blocks)
            }
            "columns" => {
                let Some(Value::Int(count)) = element.field("count") else {
                    return unexpected(element);
                };
                let attributes = attributes("", "columns-flow", vec![("count", count.to_string())]);
                Block::Div(attributes, self.body(element)?)
            }
            "stack" => {
                let direction = match element.field("dir") {
                    Some(Value::Direction(direction)) => direction,
                    _ => "ltr",
                };
                let mut children = Vec::new();
                for child in element.array("children") {
                    let blocks = self.blocks(&child.display())?;
                    children.push(Block::Div(Attr::empty(), blocks));
                }
                let attributes = attributes("", "", vec![("stack", direction.to_owned())]);
                Block::Div(attributes, children)
            }
            "line" | "divider" => Block::HorizontalRule,
            "pagebreak" => Block::Div(
                attributes("", "page-break", vec![("wrapper", "1".to_owned())]),
                vec![Block::HorizontalRule],
            ),
            "grid" | "table" => Block::Table(Box::new(self.table(element, label)?)),
            "figure" => {
                let caption = match element.field("caption") {
                    None | Some(Value::None) => Vec::new(),
                    Some(caption) => self.blocks(&caption.display())?,
                };
                let caption = Caption {
                    short: None,
                    long: caption,
                };
                let mut blocks = self.body(element)?;
                if let [Block::Table(table)] = blocks.as_mut_slice() {
                    table.caption = caption;
                    output.append(&mut blocks);
                    return Ok(());
                }
                Block::Figure(attributes(label, "", Vec::new()), caption, blocks)
            }
            "numbering" => {
                let body = element
                    .content("body")
                    .unwrap_or_else(|| content(Vec::new()));
                Block::Plain(self.inlines(&body)?.trimmed().0)
            }
            "par" => {
                let body = element
                    .content("body")
                    .unwrap_or_else(|| content(Vec::new()));
                if self.holds_blocks(&body)? {
                    return unexpected(element);
                }
                Block::Para(self.inlines(&body)?.0)
            }
            "title" => {
                if let Some(body) = element.content("body") {
                    let title = self.metadata_inlines(&body)?;
                    self.metadata.insert("title".to_owned(), title);
                }
                return Ok(());
            }
            "bibliography" => {
                self.bibliography(element, output)?;
                return Ok(());
            }
            "align" => {
                let alignment = alignment_name(element);
                let blocks = self.body(element)?;
                Block::Div(attributes("", "", vec![("align", alignment)]), blocks)
            }
            "box" => {
                let blocks = self.body(element)?;
                Block::Div(attributes("", "box", Vec::new()), blocks)
            }
            "rotate" => {
                let blocks = self.body(element)?;
                Block::Div(rotation(element), blocks)
            }
            "link" => {
                let target = link_target(element);
                let blocks = self.wrapped_blocks(element)?;
                output.extend(wrap_blocks(blocks, &|inlines| {
                    Inline::Link(Attr::empty(), inlines, target.clone())
                }));
                return Ok(());
            }
            "text" | "pad" | "place" => {
                output.extend(self.body(element)?);
                return Ok(());
            }
            name => {
                if let Some(wrap) = wrapper(name) {
                    let blocks = self.wrapped_blocks(element)?;
                    output.extend(wrap_blocks(blocks, &wrap));
                }
                return Ok(());
            }
        };
        output.push(block);
        Ok(())
    }

    fn item(&mut self, item: &Value) -> Outcome<Vec<Block>> {
        if let Value::Content(nodes) = item
            && let [Node::Element(element)] = nodes.as_slice()
            && matches!(element.name, "enum.item" | "list.item")
        {
            let body = element
                .content("body")
                .unwrap_or_else(|| content(Vec::new()));
            return self.blocks(&body);
        }
        self.blocks(&item.display())
    }

    fn bibliography(&mut self, element: &Element, output: &mut Vec<Block>) -> Outcome<()> {
        let sources = match element.field("sources") {
            Some(Value::Array(sources)) => MetaValue::List(
                sources
                    .iter()
                    .filter_map(Value::text)
                    .map(MetaValue::String)
                    .collect(),
            ),
            Some(source) => MetaValue::String(source.text().unwrap_or_default()),
            None => return unexpected(element),
        };
        self.metadata.insert("bibliography".to_owned(), sources);
        let title = match element.field("title") {
            None | Some(Value::Auto) => Some(vec![Inline::Str("References".to_owned())]),
            Some(Value::None) => None,
            Some(title) => Some(self.inlines(&title.display())?.trimmed().0),
        };
        if let Some(title) = title {
            output.push(Block::Header(1, Attr::empty(), title));
        }
        output.push(Block::Div(attributes("refs", "", Vec::new()), Vec::new()));
        Ok(())
    }

    // Inlines

    pub(super) fn inlines(&mut self, nodes: &[Node]) -> Outcome<Inlines> {
        let mut output = Inlines::default();
        let mut index = 0;
        while let Some(node) = nodes.get(index) {
            self.evaluator.spend(1)?;
            index += 1;
            match node {
                Node::Text(text) | Node::Raw(text) => {
                    let text_inlines = Inlines::text(text);
                    self.evaluator.produce(text_inlines.0.len(), text.len())?;
                    output.append(text_inlines);
                }
                Node::Label(label) => {
                    let attributes = attributes(label, "", Vec::new());
                    output.append(Inlines::one(Inline::Span(attributes, Vec::new())));
                }
                Node::Element(element) if element.name == "parbreak" && index == nodes.len() => {
                    output.append(Inlines::one(Inline::SoftBreak));
                }
                Node::Element(element) => {
                    if self.citation(element).is_some() {
                        // Neighbouring citations form one group.
                        let mut citations = Vec::new();
                        index -= 1;
                        let mut next = index;
                        while let Some(node) = nodes.get(next) {
                            match node {
                                Node::Element(element) => {
                                    let Some(citation) = self.citation(element) else {
                                        break;
                                    };
                                    citations.push(citation);
                                    index = next + 1;
                                }
                                Node::Text(text) if text.trim().is_empty() => {}
                                _ => break,
                            }
                            next += 1;
                        }
                        let text = citations
                            .iter()
                            .map(|citation| Inline::Str(format!("[{}]", citation.id)))
                            .collect();
                        output.append(Inlines::one(Inline::Cite(citations, text)));
                    } else {
                        let inlines = self.inline(element)?;
                        output.append(inlines);
                    }
                }
            }
        }
        Ok(output)
    }

    fn citation(&self, element: &Element) -> Option<Citation> {
        let (field, mode) = match element.name {
            "ref" => ("target", CitationMode::NormalCitation),
            "cite" => (
                "key",
                match element.field("form").and_then(Value::text).as_deref() {
                    Some("prose") => CitationMode::AuthorInText,
                    Some("year") => CitationMode::SuppressAuthor,
                    _ => CitationMode::NormalCitation,
                },
            ),
            _ => return None,
        };
        let Some(Value::Label(id)) = element.field(field) else {
            return None;
        };
        if element.name == "ref" && self.labels.contains(&**id) {
            return None;
        }
        Some(Citation {
            id: id.to_string(),
            prefix: Vec::new(),
            suffix: Vec::new(),
            mode,
            note_number: 0,
            hash: 0,
        })
    }

    fn inline_body(&mut self, element: &Element) -> Outcome<Vec<Inline>> {
        match element.content("body") {
            Some(body) => Ok(self.inlines(&body)?.0),
            None => Ok(Vec::new()),
        }
    }

    fn inline(&mut self, element: &Element) -> Outcome<Inlines> {
        if is_block_element(element) {
            return unexpected(element);
        }
        if let Some(wrap) = wrapper(element.name) {
            let Some(body) = element.content("body") else {
                return Ok(Inlines::one(wrap(Vec::new())));
            };
            let (body, ends) = match body.split_last() {
                Some((last, rest)) if is_parbreak(last) => (rest, true),
                _ => (body.as_slice(), false),
            };
            let mut output = Inlines::one(wrap(self.inlines(body)?.0));
            if ends {
                output.append(Inlines::one(Inline::SoftBreak));
            }
            return Ok(output);
        }
        let inline = match element.name {
            "linebreak" => Inline::LineBreak,
            "text" => {
                let body = self.inline_body(element)?;
                let weight = element.field("weight").and_then(Value::text);
                if weight.as_deref() != Some("bold") {
                    return Ok(Inlines(body));
                }
                Inline::Strong(body)
            }
            "pad" | "place" => return Ok(Inlines(self.inline_body(element)?)),
            "raw" => Inline::Code(Attr::empty(), raw_text(element)),
            "quote" => Inline::Quoted(
                QuoteType::DoubleQuote,
                Inlines(self.inline_body(element)?).trimmed().0,
            ),
            "box" => Inline::Span(
                attributes("", "box", Vec::new()),
                self.inline_body(element)?,
            ),
            "align" => Inline::Span(
                attributes("", "", vec![("align", alignment_name(element))]),
                self.inline_body(element)?,
            ),
            "rotate" => Inline::Span(rotation(element), self.inline_body(element)?),
            "h" => return Ok(Inlines::str(space(element.field("amount")))),
            "footnote" => {
                let body = match element.field("body") {
                    Some(body) if body.is_content_like() => self.blocks(&body.display())?,
                    _ => Vec::new(),
                };
                Inline::Note(body)
            }
            "link" => {
                let target = link_target(element);
                let body = match element.content("body") {
                    Some(body) if !body.is_empty() => self.inlines(&body)?.0,
                    _ => {
                        let url = target.url.as_str();
                        let shown = url
                            .strip_prefix("mailto:")
                            .or_else(|| url.strip_prefix("tel:"))
                            .unwrap_or(url);
                        Inlines::text(shown).0
                    }
                };
                Inline::Link(Attr::empty(), body, target)
            }
            "ref" => {
                let Some(Value::Label(name)) = element.field("target") else {
                    return unexpected(element);
                };
                let supplement = match element.field("supplement") {
                    Some(value) if value.is_content_like() => self.inlines(&value.display())?.0,
                    // Only the `@` syntax has a default text.
                    None => Vec::new(),
                    Some(_) => vec![Inline::Str(format!("[{name}]"))],
                };
                let target = Target {
                    url: format!("#{name}"),
                    title: String::new(),
                };
                Inline::Link(attributes("", "ref", Vec::new()), supplement, target)
            }
            "cite" => return unexpected(element),
            "image" => self.image(element)?,
            "math.equation" => {
                let kind = match element.field("block") {
                    Some(Value::Bool(true)) => MathType::DisplayMath,
                    _ => MathType::InlineMath,
                };
                let body = element
                    .content("body")
                    .unwrap_or_else(|| content(Vec::new()));

                match crate::texmath::content_to_tex(&body) {
                    Ok(tex) => Inline::Math(kind, tex),
                    Err(error) => return fail(error),
                }
            }
            _ => return Ok(Inlines::default()),
        };
        Ok(Inlines::one(inline))
    }

    fn image(&mut self, element: &Element) -> Outcome<Inline> {
        let Some(Value::Str(source)) = element.field("source") else {
            return unexpected(element);
        };
        let sizes = ["width", "height"]
            .into_iter()
            .filter_map(|name| {
                let value = element.field(name)?;
                (!matches!(value, Value::Auto | Value::None)).then(|| (name, value.repr()))
            })
            .collect();
        let alternative = element.field("alt").and_then(Value::text);
        let url = self.media(source)?;
        Ok(Inline::Image(
            attributes("", "", sizes),
            Inlines::text(&alternative.unwrap_or_default()).0,
            Target {
                url,
                title: String::new(),
            },
        ))
    }

    /// Path of an image from the working directory. An image the context grants
    /// access to is embedded; any other stays a reference and is not read.
    fn media(&mut self, source: &str) -> Outcome<String> {
        let url = self.path_from_input(source);
        let Ok(ResolvedResource::Embedded { mut asset, .. }) = self.context.resolve(source) else {
            return Ok(url);
        };
        let digest = asset.digest;
        if !asset.logical_paths.contains(&url) {
            asset.logical_paths.push(url.clone());
        }
        if let Err(error) = self.media.insert(asset) {
            return fail(error.to_string());
        }
        self.media_references.push(MediaReference {
            logical_path: url.clone(),
            digest,
        });
        Ok(url)
    }

    /// A path in the document, joined to the directory of the input file. The
    /// reference converter joins addresses of remote images as well.
    fn path_from_input(&self, path: &str) -> String {
        let directory = self
            .context
            .source()
            .filter(|_| self.context.source_path().is_some())
            .and_then(|source| source.rsplit_once(['/', '\\']))
            .map(|(directory, _)| directory)
            .filter(|directory| *directory != ".");
        match directory {
            Some(directory) if !path.starts_with('/') => {
                let separator = if path.is_empty() { "" } else { "/" };
                format!("{directory}{separator}{path}")
            }
            _ => path.to_owned(),
        }
    }

    // Metadata

    fn metadata_inlines(&mut self, body: &Content) -> Outcome<MetaValue> {
        if self.holds_blocks(body)? {
            return Ok(MetaValue::Inlines(Vec::new()));
        }
        Ok(MetaValue::Inlines(self.inlines(body)?.0))
    }

    /// Metadata from the arguments of `set document`.
    pub(super) fn document_metadata(&mut self) -> Outcome<()> {
        let styles = self.evaluator.styles.clone();
        let Some(document) = styles.get("document") else {
            return Ok(());
        };
        for (name, value) in &document.named {
            let value = match (&**name, value) {
                (_, Value::None) => continue,
                ("title", value) if value.is_content_like() => {
                    let body = value.display();
                    if self.holds_blocks(&body)? {
                        continue;
                    }
                    self.metadata_inlines(&body)?
                }
                ("author" | "keywords", Value::Array(items)) => {
                    if items.is_empty() {
                        continue;
                    }
                    let mut values = Vec::new();
                    for item in items.iter() {
                        values.push(self.metadata_inlines(&item.display())?);
                    }
                    MetaValue::List(values)
                }
                ("author", value) => {
                    MetaValue::List(vec![self.metadata_inlines(&value.display())?])
                }
                ("date", Value::DateTime(date)) => {
                    let parts = [
                        super::value::DateTime {
                            time: None,
                            ..*date
                        },
                        super::value::DateTime {
                            date: None,
                            ..*date
                        },
                    ];
                    let shown: Vec<_> = parts
                        .iter()
                        .map(super::value::display_datetime)
                        .filter(|part| !part.is_empty())
                        .collect();
                    MetaValue::Inlines(Inlines::text(&shown.join(" ")).0)
                }
                ("date", value) => self.metadata_inlines(&value.display())?,
                _ => continue,
            };
            self.metadata.insert(name.to_string(), value);
        }
        Ok(())
    }

    // Tables

    fn table(&mut self, element: &Element, label: &str) -> Outcome<Table> {
        let widths: Vec<Option<f64>> = match element.field("columns") {
            Some(Value::Int(count)) => {
                let count = usize::try_from(*count).unwrap_or(0);
                if count > MAX_TABLE_CELLS {
                    return fail("table has too many columns");
                }
                self.evaluator.spend(count)?;
                vec![None; count]
            }
            Some(Value::Array(columns)) => {
                let fractions: Vec<_> = columns
                    .iter()
                    .map(|column| match column {
                        Value::Fraction(fraction) => Some(*fraction),
                        _ => None,
                    })
                    .collect();
                let total: f64 = fractions.iter().flatten().sum();
                if fractions.iter().all(Option::is_some) && total > 0.0 {
                    fractions
                        .into_iter()
                        .map(|fraction| fraction.map(|fraction| fraction / total))
                        .collect()
                } else {
                    vec![None; fractions.len()]
                }
            }
            None | Some(Value::Auto | Value::None) => vec![None],
            Some(_) => return unexpected(element),
        };
        let mut columns = Vec::with_capacity(widths.len());
        for (index, width) in widths.into_iter().enumerate() {
            let alignment = match element.field("align") {
                Some(Value::Array(alignments)) => alignments.get(index).cloned(),
                Some(Value::Function(function)) => Some(self.column_alignment(function, index)?),
                other => other.cloned(),
            };
            columns.push(ColumnSpec {
                alignment: alignment.as_ref().map_or(Alignment::Default, alignment_of),
                width,
            });
        }
        let mut sections: [Vec<Cell>; 3] = Default::default();
        for child in element.array("children") {
            let Value::Content(child) = child else {
                match child {
                    Value::Str(_) | Value::Symbol(_) => {
                        sections[1].push(self.cell(&child.display())?);
                        continue;
                    }
                    _ => break,
                }
            };
            let section = match child.as_slice() {
                [Node::Element(element)] => match element.name {
                    "table.hline" | "table.vline" | "grid.hline" | "grid.vline" => continue,
                    "table.header" => Some((0, element)),
                    "table.footer" => Some((2, element)),
                    "grid.header" | "grid.footer" => {
                        sections[1].push(empty_cell());
                        continue;
                    }
                    _ => None,
                },
                _ => None,
            };
            match section {
                None => {
                    let cell = self.cell(child)?;
                    sections[1].push(cell);
                }
                Some((index, element)) => {
                    for item in element.array("children") {
                        if is_rule(item) {
                            continue;
                        }
                        let cell = self.cell(&item.display())?;
                        sections[index].push(cell);
                    }
                }
            }
        }
        let is_simple = |cell: &Cell| matches!(cell.blocks.as_slice(), [] | [Block::Para(_)]);
        if sections.iter().flatten().all(is_simple) {
            for cell in sections.iter_mut().flatten() {
                if let Some(block) = cell.blocks.first_mut()
                    && let Block::Para(inlines) = block
                {
                    *block = Block::Plain(std::mem::take(inlines));
                }
            }
        }
        let [head, body, foot] = sections;
        Ok(Table {
            attr: attributes(label, "", Vec::new()),
            caption: Caption {
                short: None,
                long: Vec::new(),
            },
            head: TableHead {
                attr: Attr::empty(),
                rows: self.rows(head, columns.len())?,
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: self.rows(body, columns.len())?,
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: self.rows(foot, columns.len())?,
            },
            columns,
        })
    }

    fn column_alignment(&mut self, function: &Function, column: usize) -> Outcome<Value> {
        let arguments = Arguments {
            positional: vec![Value::Int(column as i128), Value::Int(0)],
            named: Vec::new(),
        };
        self.evaluator.call(function, arguments)
    }

    fn cell(&mut self, content: &Content) -> Outcome<Cell> {
        let mut cell = empty_cell();
        let body = match content.as_slice() {
            [Node::Element(element)] if matches!(element.name, "table.cell" | "grid.cell") => {
                let span = |name: &str| match element.field(name) {
                    Some(Value::Int(span)) => i64::try_from(*span).unwrap_or(1).max(1),
                    _ => 1,
                };
                cell.column_span = span("colspan");
                cell.row_span = span("rowspan");
                if let Some(alignment) = element.field("align") {
                    cell.alignment = alignment_of(alignment);
                }
                element.content("body")
            }
            _ => Some(content.clone()),
        };
        if let Some(body) = body {
            cell.blocks = self.blocks(&body)?;
        }
        Ok(cell)
    }

    /// Lay cells out in rows, clipping spans that leave the table.
    fn rows(&mut self, cells: Vec<Cell>, columns: usize) -> Outcome<Vec<Row>> {
        let row = |cells| Row {
            attr: Attr::empty(),
            cells,
        };
        if columns == 0 {
            return Ok(if cells.is_empty() {
                Vec::new()
            } else {
                vec![row(Vec::new())]
            });
        }
        let mut rows: Vec<Row> = Vec::new();
        // Rows each column is still covered for by a cell above.
        let mut covered = vec![0i64; columns];
        let mut cells = cells.into_iter().peekable();
        while cells.peek().is_some() {
            self.evaluator.spend(columns)?;
            let mut current = Vec::new();
            let mut column = 0;
            while column < columns {
                if covered[column] > 0 {
                    covered[column] -= 1;
                    column += 1;
                    continue;
                }
                let span = |cell: &Cell| usize::try_from(cell.column_span).unwrap_or(1);
                // A cell that does not fit moves to the next row.
                let wanted = cells.peek().map_or(1, span).clamp(1, columns);
                let free = covered[column..]
                    .iter()
                    .take(wanted)
                    .take_while(|covered| **covered == 0)
                    .count();
                let fits = cells
                    .peek()
                    .is_some_and(|cell| span(cell).min(columns) <= free || column == 0);
                let mut cell = cells.next_if(|_| fits).unwrap_or_else(empty_cell);
                let span = span(&cell).min(free);
                cell.column_span = span as i64;
                for covered in &mut covered[column..column + span] {
                    *covered = cell.row_span - 1;
                }
                column += span;
                current.push(cell);
            }
            rows.push(row(current));
        }
        let count = rows.len() as i64;
        for (index, row) in rows.iter_mut().enumerate() {
            for cell in &mut row.cells {
                cell.row_span = cell.row_span.min(count - index as i64);
            }
        }
        Ok(rows)
    }
}

fn is_rule(value: &Value) -> bool {
    matches!(value, Value::Content(content) if matches!(
        content.as_slice(),
        [Node::Element(element)] if element.name.ends_with("line") && element.name.contains('.')
    ))
}

fn empty_cell() -> Cell {
    Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks: Vec::new(),
    }
}

fn alignment_of(value: &Value) -> Alignment {
    match value {
        Value::Alignment(Some(horizontal), _) => match horizontal {
            Horizontal::Left | Horizontal::Start => Alignment::Left,
            Horizontal::Right | Horizontal::End => Alignment::Right,
            Horizontal::Center => Alignment::Center,
        },
        _ => Alignment::Default,
    }
}

fn alignment_name(element: &Element) -> String {
    element
        .field("alignment")
        .map_or_else(|| "none".to_owned(), Value::repr)
}

fn rotation(element: &Element) -> Attr {
    let angle = match element.field("angle") {
        Some(Value::Angle(degrees)) => vec![("angle", super::value::float(*degrees))],
        _ => Vec::new(),
    };
    attributes("", "rotate", angle)
}

fn unexpected<T>(element: &Element) -> Outcome<T> {
    fail(format!("unexpected element {:?}", element.name))
}

fn raw_text(element: &Element) -> String {
    element
        .field("text")
        .and_then(Value::text)
        .unwrap_or_default()
        .replace('\r', "")
}

fn link_target(element: &Element) -> Target {
    let url = match element.field("dest") {
        Some(Value::Str(url)) => url.to_string(),
        Some(Value::Label(label)) => format!("#{label}"),
        _ => "#".to_owned(),
    };
    Target {
        url,
        title: String::new(),
    }
}

fn wrap_blocks(blocks: Vec<Block>, wrap: &dyn Fn(Vec<Inline>) -> Inline) -> Vec<Block> {
    blocks
        .into_iter()
        .map(|block| match block {
            Block::Para(inlines) => Block::Para(vec![wrap(inlines)]),
            Block::Plain(inlines) => Block::Plain(vec![wrap(inlines)]),
            Block::Header(level, attributes, inlines) => {
                Block::Header(level, attributes, vec![wrap(inlines)])
            }
            Block::Div(attributes, blocks)
                if !attributes.key_values.iter().any(|(key, _)| key == "stack") =>
            {
                Block::Div(attributes, wrap_blocks(blocks, wrap))
            }
            Block::Figure(attributes, caption, blocks) => {
                Block::Figure(attributes, caption, wrap_blocks(blocks, wrap))
            }
            other => other,
        })
        .collect()
}

fn numbering_style(value: Option<&Value>) -> (ListNumberStyle, ListNumberDelimiter) {
    let default = (
        ListNumberStyle::DefaultStyle,
        ListNumberDelimiter::DefaultDelim,
    );
    let Some(Value::Str(pattern)) = value else {
        return default;
    };
    let characters: Vec<_> = pattern.chars().collect();
    let (number, delimiter) = match characters.as_slice() {
        ['(', number, ')'] => (*number, ListNumberDelimiter::TwoParens),
        [number, ')'] => (*number, ListNumberDelimiter::OneParen),
        [number, '.'] => (*number, ListNumberDelimiter::Period),
        _ => return default,
    };
    let style = match number {
        '1' => ListNumberStyle::Decimal,
        'a' => ListNumberStyle::LowerAlpha,
        'A' => ListNumberStyle::UpperAlpha,
        'i' => ListNumberStyle::LowerRoman,
        'I' => ListNumberStyle::UpperRoman,
        _ => return default,
    };
    (style, delimiter)
}

/// Characters as wide as a horizontal space.
fn space(amount: Option<&Value>) -> String {
    let ems = match amount {
        Some(Value::Fraction(_)) => 1.0,
        Some(Value::Length(length)) => single_ems(length),
        _ => 1.0 / 3.0,
    };
    let mut output = String::new();
    if ems < 0.0 {
        output.push('\u{200b}');
        return output;
    }
    let quads = ems.floor().min(100.0);
    let mut rest = ems - ems.floor();
    if rest * 18.0 > 9.0 + 1e-9 {
        output.push('\u{2000}');
        rest -= 0.5;
    }
    output.push(match rest * 18.0 - 1e-9 {
        units if units <= 2.0 => '\u{200a}',
        units if units <= 3.0 => '\u{2006}',
        units if units <= 4.0 => '\u{a0}',
        units if units <= 5.0 => '\u{2005}',
        units if units <= 7.0 => '\u{2004}',
        _ => '\u{2000}',
    });
    output.extend(std::iter::repeat_n('\u{2001}', quads as usize));
    output
}

fn single_ems(length: &Length) -> f64 {
    match length.single() {
        Some((amount, Unit::Em)) => amount,
        Some((amount, Unit::Pt)) => amount / 12.0,
        _ => 1.0 / 3.0,
    }
}
