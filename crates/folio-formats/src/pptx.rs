//! Bounded PresentationML input reader. The typed part model deliberately keeps package
//! relationships separate from the AST projection so later writers can reuse it.
use crate::{
    office_package::{OfficePackage, RelationshipTarget},
    package::PackageLimits,
    registry::{FormatError, FormatOptions, Reader},
};
use folio_core::{
    model::{
        Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, MediaReference, Row,
        Table, TableBody, TableFoot, TableHead, Target,
    },
    resource::ConversionContext,
};
use quick_xml::{Reader as XmlReader, events::Event};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Cursor,
};

const MAX_BULLET_LEVEL: usize = 8;

/// OPC parts used by a presentation, ordered by the presentation's slide list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PresentationParts {
    pub presentation: String,
    pub slides: Vec<SlidePart>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlidePart {
    pub part_name: String,
    pub relationship_id: String,
    pub notes: Option<String>,
    pub layout: Option<String>,
    pub images: Vec<String>,
}

pub struct PptxReader;
impl Reader for PptxReader {
    fn supports_extension(&self, name: &str) -> bool {
        name == "pptx"
    }
    fn read(
        &self,
        source: &[u8],
        _options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context
            .check_input_size(source.len())
            .map_err(|e| FormatError::new("pptx", e.message))?;
        read(source, context)
    }
}

fn fail(error: impl std::fmt::Display) -> FormatError {
    FormatError::new("pptx", error.to_string())
}
fn attr_value(start: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> Option<String> {
    start
        .attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == key)
        .and_then(|a| String::from_utf8(a.value.into_owned()).ok())
}
fn local_name(name: &[u8]) -> &[u8] {
    name.rsplit(|b| *b == b':').next().unwrap_or(name)
}

fn parse_slide_order(xml: &[u8]) -> Result<Vec<String>, FormatError> {
    let mut reader = XmlReader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut ids = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e))
                if local_name(e.name().as_ref()) == b"sldId" =>
            {
                let relationship_id = e
                    .attributes()
                    .flatten()
                    .find(|a| a.key.as_ref().ends_with(b":id"));
                if let Some(id) =
                    relationship_id.and_then(|a| String::from_utf8(a.value.into_owned()).ok())
                {
                    ids.push(id);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(fail(e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(ids)
}
fn relationships(xml: &[u8]) -> Result<Vec<(String, String, String)>, FormatError> {
    let mut reader = XmlReader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e))
                if local_name(e.name().as_ref()) == b"Relationship" =>
            {
                if let (Some(id), Some(kind), Some(target)) = (
                    attr_value(&e, b"Id"),
                    attr_value(&e, b"Type"),
                    attr_value(&e, b"Target"),
                ) {
                    out.push((id, kind, target));
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(fail(e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}
#[derive(Clone, Debug, PartialEq)]
struct SlideParagraph {
    inlines: Vec<Inline>,
    bullet_level: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
enum SlideElement {
    Paragraph(SlideParagraph),
    Heading(Vec<Inline>),
    Table(Vec<Vec<Vec<Vec<Inline>>>>),
    Image {
        relationship_id: String,
        alt: String,
        title: String,
    },
}

fn paragraph_inlines(text: &str) -> Vec<Inline> {
    let words = text.split_whitespace().collect::<Vec<_>>();
    let mut inlines = Vec::with_capacity(words.len().saturating_mul(2).saturating_sub(1));
    for (index, word) in words.into_iter().enumerate() {
        if index > 0 {
            inlines.push(Inline::Space);
        }
        inlines.push(Inline::Str(word.to_owned()));
    }
    inlines
}

fn placeholder_types(xml: &[u8]) -> Result<BTreeMap<String, String>, FormatError> {
    let mut reader = XmlReader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut types = BTreeMap::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e) | Event::Empty(e)) if local_name(e.name().as_ref()) == b"ph" => {
                if let (Some(index), Some(kind)) = (attr_value(&e, b"idx"), attr_value(&e, b"type"))
                {
                    types.insert(index, kind);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(fail(e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(types)
}

fn master_body_bullet_levels(xml: &[u8]) -> Result<BTreeSet<usize>, FormatError> {
    let mut reader = XmlReader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut in_body_style = false;
    let mut current_level = None;
    let mut has_bullet = false;
    let mut bullet_disabled = false;
    let mut levels = BTreeSet::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e) | Event::Empty(e))
                if local_name(e.name().as_ref()) == b"bodyStyle" =>
            {
                in_body_style = true;
            }
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"bodyStyle" => {
                in_body_style = false;
                current_level = None;
            }
            Ok(Event::Start(e) | Event::Empty(e)) if in_body_style => {
                let qualified_name = e.name();
                let name = local_name(qualified_name.as_ref());
                if let Some(level) = name
                    .strip_prefix(b"lvl")
                    .and_then(|suffix| suffix.strip_suffix(b"pPr"))
                    .and_then(|number| std::str::from_utf8(number).ok())
                    .and_then(|number| number.parse::<usize>().ok())
                    .filter(|number| (1..=9).contains(number))
                {
                    current_level = Some(level - 1);
                    has_bullet = false;
                    bullet_disabled = false;
                } else if current_level.is_some() && name == b"buChar" {
                    has_bullet = true;
                } else if current_level.is_some() && name == b"buNone" {
                    bullet_disabled = true;
                }
            }
            Ok(Event::End(e)) if in_body_style => {
                let qualified_name = e.name();
                let name = local_name(qualified_name.as_ref());
                if name
                    .strip_prefix(b"lvl")
                    .and_then(|suffix| suffix.strip_suffix(b"pPr"))
                    .is_some()
                {
                    if let Some(level) = current_level.take() {
                        if has_bullet && !bullet_disabled {
                            levels.insert(level);
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(fail(e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(levels)
}

fn layout_bullet_overrides(
    xml: &[u8],
) -> Result<BTreeMap<String, BTreeMap<usize, bool>>, FormatError> {
    let mut reader = XmlReader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut placeholder_index = None;
    let mut in_list_style = false;
    let mut current_level = None;
    let mut has_bullet = false;
    let mut bullet_disabled = false;
    let mut styles = BTreeMap::<String, BTreeMap<usize, bool>>::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == b"sp" => {
                placeholder_index = None;
                in_list_style = false;
            }
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"sp" => {
                placeholder_index = None;
                in_list_style = false;
                current_level = None;
            }
            Ok(Event::Start(e) | Event::Empty(e)) if local_name(e.name().as_ref()) == b"ph" => {
                placeholder_index = attr_value(&e, b"idx");
            }
            Ok(Event::Start(e))
                if local_name(e.name().as_ref()) == b"lstStyle" && placeholder_index.is_some() =>
            {
                in_list_style = true;
            }
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"lstStyle" => {
                in_list_style = false;
                current_level = None;
            }
            Ok(Event::Start(e) | Event::Empty(e)) if in_list_style => {
                let qualified_name = e.name();
                let name = local_name(qualified_name.as_ref());
                if let Some(level) = name
                    .strip_prefix(b"lvl")
                    .and_then(|suffix| suffix.strip_suffix(b"pPr"))
                    .and_then(|number| std::str::from_utf8(number).ok())
                    .and_then(|number| number.parse::<usize>().ok())
                    .filter(|number| (1..=9).contains(number))
                {
                    current_level = Some(level - 1);
                    has_bullet = false;
                    bullet_disabled = false;
                } else if current_level.is_some() && name == b"buChar" {
                    has_bullet = true;
                } else if current_level.is_some() && name == b"buNone" {
                    bullet_disabled = true;
                }
            }
            Ok(Event::End(e)) if in_list_style => {
                let qualified_name = e.name();
                let name = local_name(qualified_name.as_ref());
                if name
                    .strip_prefix(b"lvl")
                    .and_then(|suffix| suffix.strip_suffix(b"pPr"))
                    .is_some()
                {
                    if let (Some(index), Some(level)) =
                        (placeholder_index.as_ref(), current_level.take())
                    {
                        if has_bullet || bullet_disabled {
                            styles
                                .entry(index.clone())
                                .or_default()
                                .insert(level, has_bullet && !bullet_disabled);
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(fail(e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(styles)
}

fn slide_text(
    xml: &[u8],
    inherited_placeholders: &BTreeMap<String, String>,
    body_bullet_levels: &BTreeSet<usize>,
    layout_bullet_levels: &BTreeMap<String, BTreeMap<usize, bool>>,
) -> Result<Vec<SlideElement>, FormatError> {
    let mut reader = XmlReader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut in_text = false;
    let mut current = String::new();
    let mut current_paragraph_level = 0usize;
    let mut current_list_level = None;
    let mut current_bullet_disabled = false;
    let mut current_cell: Option<Vec<Vec<Inline>>> = None;
    let mut current_row = Vec::new();
    let mut table_rows = Vec::new();
    let mut current_picture: Option<(String, String)> = None;
    let mut picture_relationship = None;
    let mut current_placeholder = None;
    let mut current_placeholder_index = None;
    let mut elements = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == b"sp" => {
                current_placeholder = None;
                current_placeholder_index = None;
            }
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"sp" => {
                current_placeholder = None;
                current_placeholder_index = None;
            }
            Ok(Event::Start(e) | Event::Empty(e)) if local_name(e.name().as_ref()) == b"ph" => {
                let kind = attr_value(&e, b"type");
                let index = attr_value(&e, b"idx");
                current_placeholder_index = index.clone();
                current_placeholder = match (kind, index) {
                    (Some(kind), Some(index))
                        if matches!(kind.as_str(), "title" | "ctrTitle") && index != "0" =>
                    {
                        Some("ignored".to_owned())
                    }
                    (Some(kind), _) => Some(kind),
                    (None, Some(index)) => inherited_placeholders.get(&index).cloned(),
                    (None, None) => None,
                };
            }
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == b"pic" => {
                current_picture = Some((String::new(), String::new()));
                picture_relationship = None;
            }
            Ok(Event::Start(e) | Event::Empty(e))
                if current_picture.is_some() && local_name(e.name().as_ref()) == b"cNvPr" =>
            {
                if let Some((title, alt)) = current_picture.as_mut() {
                    *title = attr_value(&e, b"name").unwrap_or_default();
                    *alt = attr_value(&e, b"descr").unwrap_or_default();
                }
            }
            Ok(Event::Start(e) | Event::Empty(e))
                if current_picture.is_some() && local_name(e.name().as_ref()) == b"blip" =>
            {
                picture_relationship = attr_value(&e, b"embed");
            }
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"pic" => {
                if let (Some((title, alt)), Some(relationship_id)) =
                    (current_picture.take(), picture_relationship.take())
                {
                    elements.push(SlideElement::Image {
                        relationship_id,
                        alt,
                        title,
                    });
                }
            }
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == b"tbl" => {
                table_rows.clear();
            }
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == b"tr" => {
                current_row.clear();
            }
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == b"tc" => {
                current_cell = Some(Vec::new());
            }
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"tc" => {
                current_row.push(current_cell.take().unwrap_or_default());
            }
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"tr" => {
                table_rows.push(std::mem::take(&mut current_row));
            }
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"tbl" => {
                elements.push(SlideElement::Table(std::mem::take(&mut table_rows)));
            }
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == b"p" => {
                current.clear();
                current_paragraph_level = 0;
                current_list_level = None;
                current_bullet_disabled = false;
            }
            Ok(Event::Start(e) | Event::Empty(e)) if local_name(e.name().as_ref()) == b"pPr" => {
                current_paragraph_level = attr_value(&e, b"lvl")
                    .and_then(|level| level.parse::<usize>().ok())
                    .unwrap_or(0);
            }
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == b"t" => in_text = true,
            Ok(Event::Start(e) | Event::Empty(e)) if local_name(e.name().as_ref()) == b"buNone" => {
                current_bullet_disabled = true;
            }
            Ok(Event::Start(e) | Event::Empty(e)) if local_name(e.name().as_ref()) == b"buChar" => {
                if current_paragraph_level > MAX_BULLET_LEVEL {
                    return Err(FormatError::new(
                        "pptx",
                        format!("bullet level exceeds the supported maximum {MAX_BULLET_LEVEL}"),
                    ));
                }
                current_bullet_disabled = false;
                current_list_level = Some(current_paragraph_level);
            }
            Ok(Event::Text(t)) if in_text => current.push_str(&t.decode().map_err(fail)?),
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"t" => in_text = false,
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"p" => {
                let inlines = paragraph_inlines(&current);
                if !inlines.is_empty() && current_placeholder.as_deref() != Some("ignored") {
                    let inherited_bullet = current_placeholder_index
                        .as_ref()
                        .and_then(|index| layout_bullet_levels.get(index))
                        .and_then(|levels| levels.get(&current_paragraph_level))
                        .copied()
                        .unwrap_or_else(|| body_bullet_levels.contains(&current_paragraph_level));
                    if let Some(cell) = current_cell.as_mut() {
                        cell.push(inlines);
                    } else if matches!(current_placeholder.as_deref(), Some("title" | "ctrTitle")) {
                        elements.push(SlideElement::Heading(inlines));
                    } else {
                        elements.push(SlideElement::Paragraph(SlideParagraph {
                            inlines,
                            bullet_level: if current_bullet_disabled {
                                None
                            } else {
                                current_list_level.or_else(|| {
                                    (current_placeholder.as_deref() == Some("body")
                                        && inherited_bullet)
                                        .then_some(current_paragraph_level)
                                })
                            },
                        }));
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(fail(e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(elements)
}

fn notes_blocks(xml: &[u8]) -> Result<Vec<Block>, FormatError> {
    let mut reader = XmlReader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut in_body_shape = false;
    let mut in_text = false;
    let mut current = String::new();
    let mut paragraphs = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == b"sp" => {
                in_body_shape = false;
            }
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"sp" => {
                in_body_shape = false;
            }
            Ok(Event::Start(e) | Event::Empty(e))
                if local_name(e.name().as_ref()) == b"ph"
                    && attr_value(&e, b"type").as_deref() == Some("body") =>
            {
                in_body_shape = true;
            }
            Ok(Event::Start(e)) if in_body_shape && local_name(e.name().as_ref()) == b"p" => {
                current.clear();
            }
            Ok(Event::Start(e)) if in_body_shape && local_name(e.name().as_ref()) == b"t" => {
                in_text = true;
            }
            Ok(Event::Text(t)) if in_text => current.push_str(&t.decode().map_err(fail)?),
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"t" => in_text = false,
            Ok(Event::End(e)) if in_body_shape && local_name(e.name().as_ref()) == b"p" => {
                let inlines = paragraph_inlines(&current);
                if !inlines.is_empty() {
                    paragraphs.push(SlideParagraph {
                        inlines,
                        bullet_level: None,
                    });
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(fail(e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(slide_blocks(
        paragraphs
            .into_iter()
            .map(SlideElement::Paragraph)
            .collect(),
    ))
}

fn table_cell(paragraphs: Vec<Vec<Inline>>) -> Cell {
    Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks: paragraphs.into_iter().map(Block::Plain).collect(),
    }
}

fn table_block(rows: Vec<Vec<Vec<Vec<Inline>>>>) -> Option<Block> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut rows = rows.into_iter().map(|row| {
        let mut cells = row.into_iter().map(table_cell).collect::<Vec<_>>();
        cells.resize_with(columns, || table_cell(Vec::new()));
        Row {
            attr: Attr::empty(),
            cells,
        }
    });
    let head = TableHead {
        attr: Attr::empty(),
        rows: rows.next().into_iter().collect(),
    };
    let body_rows = rows.collect::<Vec<_>>();
    let table = Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: vec![
            ColumnSpec {
                alignment: Alignment::Default,
                width: None
            };
            columns
        ],
        head,
        bodies: if body_rows.is_empty() {
            Vec::new()
        } else {
            vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows,
            }]
        },
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    };
    (!table.head.rows.is_empty() || !table.bodies.is_empty()).then(|| Block::Table(Box::new(table)))
}

fn slide_blocks(elements: Vec<SlideElement>) -> Vec<Block> {
    fn list_at_level(paragraphs: &[SlideParagraph], index: &mut usize, level: usize) -> Block {
        let mut items = Vec::new();
        while let Some(paragraph) = paragraphs.get(*index) {
            let Some(item_level) = paragraph.bullet_level else {
                break;
            };
            if item_level != level {
                break;
            }
            let mut item = vec![Block::Plain(paragraph.inlines.clone())];
            *index += 1;
            while let Some(nested_level) = paragraphs.get(*index).and_then(|p| p.bullet_level) {
                if nested_level <= level {
                    break;
                }
                item.push(list_at_level(paragraphs, index, nested_level));
            }
            items.push(item);
        }
        Block::BulletList(items)
    }

    let mut blocks = Vec::new();
    let mut index = 0;
    while index < elements.len() {
        match &elements[index] {
            SlideElement::Table(rows) => {
                if let Some(table) = table_block(rows.clone()) {
                    blocks.push(table);
                }
                index += 1;
                continue;
            }
            SlideElement::Image {
                relationship_id,
                alt,
                title,
            } => {
                blocks.push(Block::Para(vec![Inline::Image(
                    Attr::empty(),
                    vec![Inline::Str(alt.clone())],
                    Target {
                        url: relationship_id.clone(),
                        title: title.clone(),
                    },
                )]));
                index += 1;
                continue;
            }
            SlideElement::Heading(inlines) => {
                blocks.push(Block::Header(2, Attr::empty(), inlines.clone()));
                index += 1;
                continue;
            }
            SlideElement::Paragraph(_) => {}
        }
        let paragraphs = elements[index..]
            .iter()
            .take_while(|element| matches!(element, SlideElement::Paragraph(_)))
            .filter_map(|element| match element {
                SlideElement::Paragraph(paragraph) => Some(paragraph.clone()),
                SlideElement::Heading(_) | SlideElement::Table(_) | SlideElement::Image { .. } => {
                    None
                }
            })
            .collect::<Vec<_>>();
        let mut paragraph_index = 0;
        while paragraph_index < paragraphs.len() {
            match paragraphs[paragraph_index].bullet_level {
                Some(level) => blocks.push(list_at_level(&paragraphs, &mut paragraph_index, level)),
                None => {
                    blocks.push(Block::Para(paragraphs[paragraph_index].inlines.clone()));
                    paragraph_index += 1;
                }
            }
        }
        index += paragraphs.len();
    }
    blocks
}

fn read(source: &[u8], context: &mut ConversionContext) -> Result<Document, FormatError> {
    let limits = PackageLimits {
        max_members: context.max_package_members(),
        max_member_bytes: context.max_input_bytes(),
        max_total_bytes: context.max_package_bytes(),
        max_xml_depth: context.max_xml_depth(),
        ..PackageLimits::default()
    };
    let mut package = OfficePackage::open(Cursor::new(source), limits).map_err(|error| {
        if error
            .to_string()
            .contains("missing end of central directory")
        {
            FormatError::new("pptx", "Failed to unpack PPTX archive: not enough bytes")
        } else {
            fail(error)
        }
    })?;
    let presentation = package.office_document().map_err(fail)?.to_owned();
    let rel_part = format!(
        "{}/_rels/{}.rels",
        presentation.rsplit_once('/').map_or("", |(d, _)| d),
        presentation.rsplit('/').next().unwrap_or(&presentation)
    );
    let rel_xml = package.read_part(&rel_part).map_err(fail)?;
    let rels = relationships(&rel_xml)?;
    let slide_ids = parse_slide_order(&package.read_part(&presentation).map_err(fail)?)?;
    let by_id: std::collections::BTreeMap<_, _> = rels
        .iter()
        .map(|(id, kind, target)| (id.clone(), (kind, target)))
        .collect();
    let mut parts = PresentationParts {
        presentation: presentation.clone(),
        slides: Vec::new(),
    };
    for id in slide_ids {
        let Some((kind, target)) = by_id.get(&id) else {
            return Err(FormatError::new(
                "pptx",
                format!("slide relationship {id} is missing"),
            ));
        };
        if !kind.ends_with("/slide") {
            return Err(FormatError::new(
                "pptx",
                format!("relationship {id} is not a slide"),
            ));
        }
        let rel = package
            .relationships(&presentation)
            .and_then(|rs| rs.get(&id));
        let path = match rel.map(|r| &r.target) {
            Some(RelationshipTarget::Internal(p)) => p.clone(),
            _ => {
                return Err(FormatError::new(
                    "pptx",
                    "external slide relationship is invalid",
                ));
            }
        };
        let layout = package
            .related_parts(&path, "/slideLayout")
            .find_map(|relationship| match &relationship.target {
                RelationshipTarget::Internal(part) => Some(part.clone()),
                RelationshipTarget::External(_) => None,
            });
        let notes = package
            .related_parts(&path, "/notesSlide")
            .find_map(|relationship| match &relationship.target {
                RelationshipTarget::Internal(part) => Some(part.clone()),
                RelationshipTarget::External(_) => None,
            });
        parts.slides.push(SlidePart {
            part_name: path,
            relationship_id: id,
            notes,
            layout,
            images: Vec::new(),
        });
        let _ = target;
    }
    // Ensure the ordering model and document projection are derived from the same package parts.
    let mut document = Document {
        api_version: vec![1, 23, 1, 2],
        ..Document::empty()
    };
    for (index, slide) in parts.slides.iter().enumerate() {
        let slide_number = index + 1;
        let xml = package.read_part(&slide.part_name).map_err(fail)?;
        let mut inherited_placeholders = BTreeMap::new();
        let mut body_bullet_levels = BTreeSet::new();
        let mut layout_bullet_levels = BTreeMap::new();
        if let Some(layout_path) = &slide.layout {
            let master_path =
                package
                    .related_parts(layout_path, "/slideMaster")
                    .find_map(|relationship| match &relationship.target {
                        RelationshipTarget::Internal(part) => Some(part.clone()),
                        RelationshipTarget::External(_) => None,
                    });
            if let Some(master_path) = master_path {
                let master_xml = package.read_part(&master_path).map_err(fail)?;
                inherited_placeholders.extend(placeholder_types(&master_xml)?);
                body_bullet_levels = master_body_bullet_levels(&master_xml)?;
            }
            let layout_xml = package.read_part(layout_path).map_err(fail)?;
            layout_bullet_levels = layout_bullet_overrides(&layout_xml)?;
            for (index, kind) in placeholder_types(&layout_xml)? {
                inherited_placeholders.entry(index).or_insert(kind);
            }
        }
        let mut blocks = slide_blocks(slide_text(
            &xml,
            &inherited_placeholders,
            &body_bullet_levels,
            &layout_bullet_levels,
        )?);
        match blocks.first_mut() {
            Some(Block::Header(_, attr, _)) => {
                attr.identifier = format!("slide-{slide_number}");
            }
            _ => {
                let mut attr = Attr::empty();
                attr.identifier = format!("slide-{slide_number}");
                document.blocks.push(Block::Header(
                    2,
                    attr,
                    vec![
                        Inline::Str("Slide".into()),
                        Inline::Space,
                        Inline::Str(slide_number.to_string()),
                    ],
                ));
            }
        }
        let relationships = package
            .relationships(&slide.part_name)
            .cloned()
            .unwrap_or_default();
        for block in &mut blocks {
            let Block::Para(inlines) = block else {
                continue;
            };
            for inline in inlines {
                let Inline::Image(_, _, target) = inline else {
                    continue;
                };
                let relationship = relationships.get(&target.url).ok_or_else(|| {
                    FormatError::new(
                        "pptx",
                        format!("image relationship {} is missing", target.url),
                    )
                })?;
                if !relationship.relationship_type.ends_with("/image") {
                    return Err(FormatError::new(
                        "pptx",
                        "picture relationship is not an image",
                    ));
                }
                let path = match &relationship.target {
                    RelationshipTarget::Internal(path) => path.clone(),
                    RelationshipTarget::External(_) => {
                        return Err(FormatError::new(
                            "pptx",
                            "external picture relationship is invalid",
                        ));
                    }
                };
                let bytes = package.read_part(&path).map_err(fail)?;
                let asset = context
                    .register_internal(
                        path.clone(),
                        package.content_type(&path).map(str::to_owned),
                        bytes,
                    )
                    .map_err(fail)?;
                let digest = asset.digest;
                document.media.insert(asset).map_err(fail)?;
                document.media_references.push(MediaReference {
                    logical_path: path.clone(),
                    digest,
                });
                target.url = path;
            }
        }
        document.blocks.extend(blocks);
        if let Some(notes) = &slide.notes {
            let notes_xml = package.read_part(notes).map_err(fail)?;
            let mut attr = Attr::empty();
            attr.classes.push("notes".into());
            document
                .blocks
                .push(Block::Div(attr, notes_blocks(&notes_xml)?));
        }
    }
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_package() -> Vec<u8> {
        use std::collections::BTreeMap;
        let xml = |s: &str| s.as_bytes().to_vec();
        let parts = BTreeMap::from([
            (
                "[Content_Types].xml".into(),
                xml(
                    r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/></Types>"#,
                ),
            ),
            (
                "_rels/.rels".into(),
                xml(
                    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="office" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#,
                ),
            ),
            (
                "ppt/presentation.xml".into(),
                xml(
                    r#"<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldIdLst><p:sldId id="1" r:id="second"/><p:sldId id="2" r:id="first"/></p:sldIdLst></p:presentation>"#,
                ),
            ),
            (
                "ppt/_rels/presentation.xml.rels".into(),
                xml(
                    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="first" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide2.xml"/><Relationship Id="second" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide9.xml"/></Relationships>"#,
                ),
            ),
            (
                "ppt/slides/slide2.xml".into(),
                xml(
                    r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:spTree><a:p><a:r><a:t>second slide</a:t></a:r></a:p></p:spTree></p:sld>"#,
                ),
            ),
            (
                "ppt/slides/slide9.xml".into(),
                xml(
                    r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:spTree><a:p><a:r><a:t>first paragraph</a:t></a:r></a:p><a:p><a:r><a:t>second paragraph</a:t></a:r></a:p></p:spTree></p:sld>"#,
                ),
            ),
        ]);
        crate::package::write_deterministic(&parts).unwrap()
    }

    #[test]
    fn complete_package_follows_relationship_order_and_paragraph_order() {
        let mut context = ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let document = read(&minimal_package(), &mut context).unwrap();
        let blocks = document
            .blocks
            .iter()
            .map(|block| match block {
                Block::Header(level, attr, inlines) => {
                    format!("Header({level}, {}, {:?})", attr.identifier, inlines)
                }
                Block::Para(v) => format!("Para({v:?})"),
                _ => panic!("expected slide headers and paragraphs"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            blocks,
            [
                "Header(2, slide-1, [Str(\"Slide\"), Space, Str(\"1\")])",
                "Para([Str(\"first\"), Space, Str(\"paragraph\")])",
                "Para([Str(\"second\"), Space, Str(\"paragraph\")])",
                "Header(2, slide-2, [Str(\"Slide\"), Space, Str(\"2\")])",
                "Para([Str(\"second\"), Space, Str(\"slide\")])"
            ]
        );
    }

    #[test]
    fn malformed_and_truncated_packages_are_rejected() {
        let mut context = ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let valid = minimal_package();
        assert!(read(&valid[..valid.len() / 2], &mut context).is_err());
        assert!(read(b"not an OPC archive", &mut context).is_err());
    }

    #[test]
    fn slide_order_comes_from_presentation_list_not_part_names() {
        let xml = br#"<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldIdLst><p:sldId id="3" r:id="slideB"/><p:sldId id="4" r:id="slideA"/></p:sldIdLst></p:presentation>"#;
        assert_eq!(parse_slide_order(xml).unwrap(), ["slideB", "slideA"]);
    }

    #[test]
    fn text_frames_become_ordered_paragraphs() {
        let xml = br#"<p:spTree xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:p><a:r><a:t>First</a:t></a:r></a:p><a:p><a:r><a:t>Second</a:t></a:r></a:p></p:spTree>"#;
        let actual = slide_text(xml, &BTreeMap::new(), &BTreeSet::new(), &BTreeMap::new()).unwrap();
        assert_eq!(
            actual,
            vec![
                SlideElement::Paragraph(SlideParagraph {
                    inlines: vec![Inline::Str("First".into())],
                    bullet_level: None,
                }),
                SlideElement::Paragraph(SlideParagraph {
                    inlines: vec![Inline::Str("Second".into())],
                    bullet_level: None,
                }),
            ]
        );
    }

    #[test]
    fn nested_bullet_paragraphs_preserve_their_list_levels() {
        let xml = br#"<p:spTree xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:p><a:pPr lvl="0"><a:buChar char="&#8226;"/></a:pPr><a:r><a:t>First</a:t></a:r></a:p><a:p><a:pPr lvl="1"><a:buChar char="&#8226;"/></a:pPr><a:r><a:t>Nested</a:t></a:r></a:p><a:p><a:pPr lvl="0"><a:buChar char="&#8226;"/></a:pPr><a:r><a:t>Second</a:t></a:r></a:p></p:spTree>"#;
        assert_eq!(
            slide_blocks(
                slide_text(xml, &BTreeMap::new(), &BTreeSet::new(), &BTreeMap::new()).unwrap()
            ),
            vec![Block::BulletList(vec![
                vec![
                    Block::Plain(vec![Inline::Str("First".into())]),
                    Block::BulletList(vec![vec![Block::Plain(vec![Inline::Str("Nested".into())])]]),
                ],
                vec![Block::Plain(vec![Inline::Str("Second".into())])],
            ])]
        );
    }

    #[test]
    fn master_body_style_marks_only_enabled_bullet_levels() {
        let xml = br#"<p:sldMaster xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:txStyles><p:bodyStyle><a:lvl1pPr><a:buChar char="&#8226;"/></a:lvl1pPr><a:lvl2pPr><a:buNone/></a:lvl2pPr></p:bodyStyle></p:txStyles></p:sldMaster>"#;
        assert_eq!(master_body_bullet_levels(xml).unwrap(), BTreeSet::from([0]));
    }

    #[test]
    fn inherited_body_placeholder_defaults_to_bullet_list() {
        let xml = br#"<p:spTree xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:sp><p:nvSpPr><p:nvPr><p:ph idx="1"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>Inherited bullet</a:t></a:r></a:p></p:txBody></p:sp></p:spTree>"#;
        let inherited = BTreeMap::from([("1".into(), "body".into())]);
        assert_eq!(
            slide_blocks(
                slide_text(xml, &inherited, &BTreeSet::from([0]), &BTreeMap::new()).unwrap()
            ),
            vec![Block::BulletList(vec![vec![Block::Plain(vec![
                Inline::Str("Inherited".into(),),
                Inline::Space,
                Inline::Str("bullet".into())
            ])]])]
        );
    }

    #[test]
    fn explicit_bullet_suppression_overrides_inherited_body_style() {
        let xml = br#"<p:spTree xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:sp><p:nvSpPr><p:nvPr><p:ph idx="1"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:pPr><a:buNone/></a:pPr><a:r><a:t>Not a bullet</a:t></a:r></a:p></p:txBody></p:sp></p:spTree>"#;
        let inherited = BTreeMap::from([("1".into(), "body".into())]);
        assert_eq!(
            slide_blocks(
                slide_text(xml, &inherited, &BTreeSet::from([0]), &BTreeMap::new()).unwrap()
            ),
            vec![Block::Para(vec![
                Inline::Str("Not".into()),
                Inline::Space,
                Inline::Str("a".into()),
                Inline::Space,
                Inline::Str("bullet".into())
            ])]
        );
    }

    #[test]
    fn table_cells_preserve_rows_and_columns() {
        let xml = br#"<p:spTree xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:tbl><a:tr><a:tc><a:p><a:r><a:t>Head A</a:t></a:r></a:p></a:tc><a:tc><a:p><a:r><a:t>Head B</a:t></a:r></a:p></a:tc></a:tr><a:tr><a:tc><a:p><a:r><a:t>Cell A</a:t></a:r></a:p></a:tc><a:tc><a:p><a:r><a:t>Cell B</a:t></a:r></a:p></a:tc></a:tr></a:tbl></p:spTree>"#;
        let blocks = slide_blocks(
            slide_text(xml, &BTreeMap::new(), &BTreeSet::new(), &BTreeMap::new()).unwrap(),
        );
        let Block::Table(table) = &blocks[0] else {
            panic!("expected a table block");
        };
        assert_eq!(table.columns.len(), 2);
        assert_eq!(table.head.rows[0].cells.len(), 2);
        assert_eq!(table.bodies[0].body_rows.len(), 1);
        assert_eq!(table.bodies[0].body_rows[0].cells.len(), 2);
        assert_eq!(
            table.head.rows[0].cells[0].blocks,
            vec![Block::Plain(vec![
                Inline::Str("Head".into()),
                Inline::Space,
                Inline::Str("A".into())
            ])]
        );
    }

    #[test]
    fn notes_projection_keeps_body_placeholder_and_ignores_other_placeholders() {
        let xml = br#"<p:notes xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:sp><p:nvSpPr><p:nvPr><p:ph type="sldNum"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>Slide number placeholder</a:t></a:r></a:p></p:txBody></p:sp><p:sp><p:nvSpPr><p:nvPr><p:ph type="body"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>Speaker note</a:t></a:r></a:p></p:txBody></p:sp></p:notes>"#;
        assert_eq!(
            notes_blocks(xml).unwrap(),
            vec![Block::Para(vec![
                Inline::Str("Speaker".into()),
                Inline::Space,
                Inline::Str("note".into())
            ])]
        );
    }

    #[test]
    fn pictures_resolve_relationships_and_register_media_bytes() {
        let mut context = ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let document = read(
            include_bytes!("../tests/compat/pptx/reader/picture.pptx"),
            &mut context,
        )
        .unwrap();
        assert_eq!(document.media_references.len(), 1);
        let reference = &document.media_references[0];
        assert_eq!(reference.logical_path, "ppt/media/image1.png");
        let asset = document.media.get(&reference.digest).unwrap();
        assert_eq!(asset.media_type.as_deref(), Some("image/png"));
        let digest = reference
            .digest
            .0
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(
            digest,
            "e5a003b1c1ff8be3fd1edb6be050f5f4b3bf3c16b75d90205c6857132424f154"
        );
    }

    #[test]
    fn bullet_level_is_bounded_before_recursive_projection() {
        let xml = br#"<p:spTree xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:p><a:pPr lvl="9"><a:buChar char="&#8226;"/></a:pPr><a:r><a:t>Too deep</a:t></a:r></a:p></p:spTree>"#;
        assert!(slide_text(xml, &BTreeMap::new(), &BTreeSet::new(), &BTreeMap::new()).is_err());
    }
}
