//! PresentationML to the document model: a heading for each slide, then the
//! content of its shapes in file order.
pub(crate) mod graphics;
mod tables;
#[cfg(test)]
mod tests;
mod text;

use self::text::{ListStyles, body_blocks, plain_text};
use crate::{
    docx::{
        reader::media_type,
        xml::{Element, Node},
    },
    office_parts::{OfficeParts, Relationships},
    registry::{FormatError, FormatOptions, Reader},
};
use folio_core::{
    model::{Attr, Block, Document, Inline, MediaReference, Target},
    resource::ConversionContext,
};
use std::{
    collections::{BTreeSet, HashMap},
    rc::Rc,
};

pub struct PptxReader;

impl Reader for PptxReader {
    fn supports_extension(&self, name: &str) -> bool {
        name == "pptx"
    }

    fn read(
        &self,
        source: &[u8],
        _: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context
            .check_input_size(source.len())
            .map_err(|error| FormatError::new("pptx", error.message))?;
        read(source, context).map_err(|message| FormatError::new("pptx", message))
    }
}

struct Slides<'a> {
    parts: OfficeParts<'a>,
    /// Layouts and masters, which many slides share.
    templates: HashMap<String, Option<Rc<Element>>>,
    images: BTreeSet<String>,
    /// Table cells that the rest of the document may hold.
    cells: usize,
}

/// What the shapes of one slide refer to.
struct SlideContext {
    relationships: Relationships,
    layout: Option<Rc<Element>>,
    master: Option<Rc<Element>>,
}

fn read(source: &[u8], context: &mut ConversionContext) -> Result<Document, String> {
    let mut slides = Slides {
        parts: OfficeParts::open(source, context)?,
        templates: HashMap::new(),
        images: BTreeSet::new(),
        cells: context.node_allowance().for_package(0),
    };
    let main = slides.parts.main_part()?;
    let presentation = slides
        .parts
        .normalized_part(&main)?
        .ok_or_else(|| format!("missing presentation {main}"))?;
    let relationships = slides.parts.relationships(&main)?;
    let mut document = Document {
        api_version: vec![1, 23, 1, 2],
        ..Document::empty()
    };
    let entries = presentation
        .child("p:sldIdLst")
        .into_iter()
        .flat_map(Element::elements)
        .filter(|element| element.name == "p:sldId");
    for (index, entry) in entries.enumerate() {
        let id = entry.attr("r:id").ok_or("slide has no relationship")?;
        let part = &relationships
            .by_id(id)
            .filter(|relationship| !relationship.external)
            .ok_or_else(|| format!("missing slide relationship {id}"))?
            .target;
        slides.slide(part, index + 1, &mut document.blocks)?;
    }
    context.allow_document_nodes(slides.parts.max_nodes());
    for path in slides.images {
        let bytes = slides.parts.bytes(&path)?;
        let asset = context
            .register_internal(path.clone(), media_type(&path).map(str::to_owned), bytes)
            .map_err(|error| error.to_string())?;
        let digest = asset.digest;
        document
            .media
            .insert(asset)
            .map_err(|error| error.to_string())?;
        document.media_references.push(MediaReference {
            logical_path: path,
            digest,
        });
    }
    Ok(document)
}

/// The placeholder that makes a shape take its formatting from the layout.
fn placeholder(shape: &Element) -> Option<&Element> {
    shape.path(&["p:nvSpPr", "p:nvPr", "p:ph"])
}

/// Type of a placeholder; `obj` is what the schema supplies.
fn placeholder_type(placeholder: &Element) -> &str {
    placeholder.attr("type").unwrap_or("obj")
}

fn is_title(shape: &Element) -> bool {
    shape.name == "p:sp"
        && placeholder(shape).is_some_and(|placeholder| {
            matches!(placeholder_type(placeholder), "title" | "ctrTitle")
        })
}

/// Replace every set of alternatives by its first choice that needs nothing
/// beyond Office 2010 drawing, or else by its fallback.
fn resolve_alternatives(element: &mut Element) {
    if !element
        .elements()
        .any(|child| child.name == "mc:AlternateContent")
    {
        for child in &mut element.children {
            if let Node::Element(child) = child {
                resolve_alternatives(child);
            }
        }
        return;
    }
    let children = std::mem::take(&mut element.children);
    for child in children {
        match child {
            Node::Element(mut child) if child.name == "mc:AlternateContent" => {
                let position = child
                    .children
                    .iter()
                    .position(|node| {
                        matches!(node, Node::Element(choice) if choice.name == "mc:Choice"
                            && choice.attr("Requires").unwrap_or_default()
                                .split_whitespace().all(|prefix| prefix == "a14"))
                    })
                    .or_else(|| {
                        child.children.iter().position(
                            |node| matches!(node, Node::Element(other) if other.name == "mc:Fallback"),
                        )
                    });
                if let Some(position) = position
                    && let Node::Element(mut chosen) = child.children.swap_remove(position)
                {
                    resolve_alternatives(&mut chosen);
                    element.children.append(&mut chosen.children);
                }
            }
            Node::Element(mut child) => {
                resolve_alternatives(&mut child);
                element.children.push(Node::Element(child));
            }
            text => element.children.push(text),
        }
    }
}

fn is_blank(inlines: &[Inline]) -> bool {
    inlines.iter().all(|inline| {
        matches!(
            inline,
            Inline::Space | Inline::SoftBreak | Inline::LineBreak
        )
    })
}

impl Slides<'_> {
    /// A layout or master. A damaged one is the same as none.
    fn template(&mut self, part: &str) -> Option<Rc<Element>> {
        if let Some(template) = self.templates.get(part) {
            return template.clone();
        }
        let template = self.parts.normalized_part(part).ok().flatten().map(Rc::new);
        self.templates.insert(part.to_owned(), template.clone());
        template
    }

    fn slide(&mut self, part: &str, number: usize, output: &mut Vec<Block>) -> Result<(), String> {
        let mut root = self
            .parts
            .normalized_part(part)?
            .ok_or_else(|| format!("missing slide {part}"))?;
        resolve_alternatives(&mut root);
        let relationships = self.parts.relationships(part)?;
        let layout_part = relationships
            .by_kind("slideLayout")
            .map(|relationship| relationship.target.clone());
        let master_part = match &layout_part {
            Some(layout) => self
                .parts
                .relationships(layout)
                .unwrap_or_default()
                .by_kind("slideMaster")
                .map(|relationship| relationship.target.clone()),
            None => None,
        };
        let notes = relationships
            .by_kind("notesSlide")
            .map(|relationship| relationship.target.clone());
        let slide = SlideContext {
            relationships,
            layout: layout_part.and_then(|part| self.template(&part)),
            master: master_part.and_then(|part| self.template(&part)),
        };

        let tree = root.path(&["p:cSld", "p:spTree"]);
        let title = tree
            .into_iter()
            .flat_map(Element::elements)
            .find(|shape| is_title(shape))
            .and_then(|shape| shape.child("p:txBody"))
            .map(plain_text)
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| {
                vec![
                    Inline::Str("Slide".into()),
                    Inline::Space,
                    Inline::Str(number.to_string()),
                ]
            });
        let mut attr = Attr::empty();
        attr.identifier = format!("slide-{number}");
        if matches!(root.attr("show"), Some("0" | "false")) {
            attr.classes.push("hidden".into());
        }
        output.push(Block::Header(2, attr, title));
        if let Some(tree) = tree {
            self.shapes(tree, &slide, output)?;
        }
        if let Some(notes) = notes {
            output.extend(self.notes(&notes));
        }
        Ok(())
    }

    fn shapes(
        &mut self,
        tree: &Element,
        slide: &SlideContext,
        output: &mut Vec<Block>,
    ) -> Result<(), String> {
        for shape in tree.elements() {
            match shape.name.as_str() {
                "p:sp" if !is_title(shape) => {
                    let placeholder = placeholder(shape);
                    if placeholder.map(placeholder_type) == Some("sldNum") {
                        continue;
                    }
                    if let Some(body) = shape.child("p:txBody") {
                        let styles = ListStyles::new(body, placeholder, slide);
                        output.extend(body_blocks(body, &styles, &slide.relationships));
                    }
                }
                "p:grpSp" => self.shapes(shape, slide, output)?,
                "p:pic" => output.extend(self.picture(shape, slide)),
                "p:graphicFrame" => self.graphic_frame(shape, slide, output)?,
                _ => {}
            }
        }
        Ok(())
    }

    /// An embedded picture. Its name serves as the title.
    fn picture(&mut self, picture: &Element, slide: &SlideContext) -> Option<Block> {
        let id = picture.path(&["p:blipFill", "a:blip"])?.attr("r:embed")?;
        let relationship = slide.relationships.by_id(id)?;
        if relationship.external || !self.parts.contains(&relationship.target) {
            return None;
        }
        self.images.insert(relationship.target.clone());
        let properties = picture.path(&["p:nvPicPr", "p:cNvPr"]);
        let property = |name: &str| {
            properties
                .and_then(|properties| properties.attr(name))
                .unwrap_or_default()
        };
        let description = match property("descr") {
            "" => Vec::new(),
            text => vec![Inline::Str(text.to_owned())],
        };
        let target = Target {
            url: relationship.target.clone(),
            title: property("name").to_owned(),
        };
        Some(Block::Para(vec![Inline::Image(
            Attr::empty(),
            description,
            target,
        )]))
    }

    /// Speaker notes: the text of the body placeholders of the notes page.
    fn notes(&mut self, part: &str) -> Option<Block> {
        let mut root = self.parts.normalized_part(part).ok().flatten()?;
        resolve_alternatives(&mut root);
        let slide = SlideContext {
            relationships: self.parts.relationships(part).unwrap_or_default(),
            layout: None,
            master: None,
        };
        let mut blocks = Vec::new();
        for shape in root.path(&["p:cSld", "p:spTree"])?.elements() {
            let placeholder = placeholder(shape);
            if shape.name != "p:sp"
                || placeholder.and_then(|placeholder| placeholder.attr("type")) != Some("body")
            {
                continue;
            }
            if let Some(body) = shape.child("p:txBody") {
                let styles = ListStyles::new(body, placeholder, &slide);
                blocks.extend(body_blocks(body, &styles, &slide.relationships));
            }
        }
        let empty = blocks
            .iter()
            .all(|block| matches!(block, Block::Para(inlines) if is_blank(inlines)));
        if empty {
            return None;
        }
        let mut attr = Attr::empty();
        attr.classes.push("notes".into());
        Some(Block::Div(attr, blocks))
    }
}
