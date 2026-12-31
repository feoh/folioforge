//! The document model to a PresentationML package.
mod presentation;
pub(crate) mod reference;
mod shapes;
#[cfg(test)]
mod tests;
mod timing;

use self::{
    presentation::{Layout, Link, Slide, SlideId, build},
    reference::Reference,
    shapes::SlideShapes,
};
use crate::{
    docx::{
        writer::{
            package::{
                authors, description, formatted_text, keywords, metadata_text, utc_timestamp,
            },
            pictures::{load_picture, media_type},
        },
        xml::escape,
    },
    package::write_deterministic,
    registry::{ArtifactSink, FormatError, FormatOptions, OutputKind, Writer},
};
use folio_core::{
    media_types,
    model::{DiagnosticCode, Document, MetaValue},
    resource::ConversionContext,
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

const FORMAT: &str = "pptx";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
const NAMESPACES: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const EMPTY_TREE: &str = "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\" /><p:cNvGrpSpPr /><p:nvPr /></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\" /><a:ext cx=\"0\" cy=\"0\" /><a:chOff x=\"0\" y=\"0\" /><a:chExt cx=\"0\" cy=\"0\" /></a:xfrm></p:grpSpPr>";
/// Slides are numbered from here in the presentation's slide list.
const FIRST_SLIDE_ID: usize = 256;

pub struct PptxWriter;

impl Writer for PptxWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        self.write_owned(document.clone(), options, context, sink)
    }

    fn write_owned(
        &self,
        document: Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        crate::highlight::validate_style(&options.syntax_highlighting, FORMAT)?;
        let reference = Reference::open(options.reference_doc.as_deref(), context)
            .map_err(|error| error.in_format(FORMAT))?;
        let bytes =
            encode(document, reference, options, context).map_err(
                |error| match missing_picture(&error) {
                    Some(source) => FormatError::missing_resource(FORMAT, source),
                    None => FormatError::new(FORMAT, error),
                },
            )?;
        sink.write_main(&bytes)
            .map_err(|error| FormatError::new(FORMAT, format!("failed writing output: {error}")))
    }

    fn output_kind(&self) -> OutputKind {
        OutputKind::Binary
    }
}

/// How the message about a missing picture ends.
const NOT_FOUND: &str = "' not found in resource path";

/// The address in a message about a missing picture.
fn missing_picture(error: &str) -> Option<&str> {
    error.strip_prefix("file '")?.strip_suffix(NOT_FOUND)
}

struct Media {
    source: String,
    file: String,
    media_type: String,
    bytes: Arc<[u8]>,
    /// Width over height in pixels.
    aspect_ratio: f64,
}

struct Output<'a> {
    document: &'a Document,
    context: &'a mut ConversionContext,
    reference: Reference,
    media: Vec<Media>,
    pdf_budget: crate::image_size::pdf::Budget,
    /// Numbers of the slides in the output.
    numbers: HashMap<SlideId, usize>,
    parts: BTreeMap<String, Vec<u8>>,
    /// The images of this slide.
    slide_images: Vec<String>,
    /// The images of the slides before, which are read again for the package.
    package_images: Vec<String>,
}

fn encode(
    mut document: Document,
    reference: Reference,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<Vec<u8>, String> {
    for name in &reference.missing_layouts {
        context.warn(
            DiagnosticCode::ResourceNotFound,
            format!(
                "Couldn't find layout named \"{name}\" in provided reference doc. Falling back to the default included with folioforge."
            ),
            None,
        );
    }
    let slides = build(&mut document, options)?;
    let count = slides.len();
    let mut output = Output {
        document: &document,
        context,
        numbers: slides
            .iter()
            .enumerate()
            .map(|(index, slide)| (slide.id, index + 1))
            .collect(),
        reference,
        media: Vec::new(),
        pdf_budget: Default::default(),
        parts: BTreeMap::new(),
        slide_images: Vec::new(),
        package_images: Vec::new(),
    };
    let mut notes = 0;
    for (index, slide) in slides.into_iter().enumerate() {
        output.slide(&slide, index + 1, &mut notes)?;
        let images = output.slide_images.drain(..).rev();
        output.package_images.extend(images);
    }
    for address in std::mem::take(&mut output.package_images) {
        output.context.record_load(&address);
    }
    output.package(count, notes)?;
    write_deterministic(&output.parts).map_err(|error| error.to_string())
}

/// Relationships that the shapes of one slide ask for.
struct SlideRelationships {
    last: usize,
    entries: Vec<String>,
    images: Vec<String>,
}

impl SlideRelationships {
    fn new() -> Self {
        Self {
            last: 0,
            entries: Vec::new(),
            images: Vec::new(),
        }
    }

    fn entry(&mut self, kind: &str, target: &str, mode: &str) -> String {
        self.last += 1;
        format!(
            "<Relationship Id=\"rId{}\" Type=\"{OFFICE}/{kind}\" Target=\"{}\"{mode} />",
            self.last,
            escape(target)
        )
    }

    /// Relate to another part of the package.
    fn add(&mut self, kind: &str, target: &str) -> usize {
        let entry = self.entry(kind, target, "");
        self.entries.push(entry);
        self.last
    }

    fn add_external(&mut self, kind: &str, target: &str) -> usize {
        let entry = self.entry(kind, target, " TargetMode=\"External\"");
        self.entries.push(entry);
        self.last
    }

    fn add_image(&mut self, file: &str) -> usize {
        let entry = self.entry("image", &format!("../media/{file}"), "");
        self.images.push(entry);
        self.last
    }

    /// All entries in Pandoc's order: images last, the latest of them first.
    fn into_entries(self) -> String {
        self.entries
            .into_iter()
            .chain(self.images.into_iter().rev())
            .collect()
    }
}

fn relationships_part(entries: &str) -> Vec<u8> {
    format!("{DECLARATION}<Relationships xmlns=\"{RELATIONSHIPS}\">{entries}</Relationships>")
        .into_bytes()
}

impl Output<'_> {
    fn add(&mut self, name: impl Into<String>, content: String) {
        self.parts.insert(name.into(), content.into_bytes());
    }

    /// Number of an image in the package. An image that the document may not
    /// use is left out with a warning; one that is missing is an error.
    fn image(&mut self, source: &str) -> Result<Option<usize>, String> {
        // Pandoc reads an image for its place and again for its size.
        self.context.record_load(source);
        self.context.record_load(source);
        if !source.starts_with("data:") {
            self.slide_images.push(source.to_owned());
        }
        if let Some(index) = self.media.iter().position(|media| media.source == source) {
            return Ok(Some(index));
        }
        let number = self
            .reference
            .last_image
            .checked_add(self.media.len())
            .and_then(|last| last.checked_add(1))
            .ok_or("reference image numbering exceeds the supported range")?;
        let asset = match load_picture(self.document, self.context, source) {
            Ok(asset) => asset,
            Err(Some(DiagnosticCode::ResourceDenied)) => {
                self.context.warn(
                    DiagnosticCode::ResourceDenied,
                    format!(
                        "could not fetch resource {source}: it is outside the directories that the document may read; replacing image with description"
                    ),
                    None,
                );
                return Ok(None);
            }
            Err(_) => return Err(format!("file '{source}{NOT_FOUND}")),
        };
        let known_type = media_types::of_path(source)
            .filter(|_| !source.starts_with("data:"))
            .or_else(|| asset.media_type.clone());
        // An image of unknown type is named after its content.
        let extension = match known_type.as_deref().and_then(media_types::extension) {
            Some(extension) => format!(".{extension}"),
            None => content_extension(&asset.bytes).to_owned(),
        };
        // No program can show other data. Pandoc shows only the description,
        // too, but leaves the file in the package without a content type.
        if extension.is_empty() {
            self.context.warn(
                DiagnosticCode::ResourceNotFound,
                format!(
                    "could not determine the type of {source}; replacing image with description"
                ),
                None,
            );
            return Ok(None);
        }
        let media_type = media_type(&asset, source);
        let aspect_ratio = shapes::aspect_ratio(&asset.bytes, &mut self.pdf_budget);
        self.pdf_budget.warn_if_run_out(source, self.context);
        self.media.push(Media {
            source: source.to_owned(),
            file: format!("image{number}{extension}"),
            media_type,
            aspect_ratio,
            bytes: asset.bytes,
        });
        Ok(Some(self.media.len() - 1))
    }

    fn link(&self, link: &Link, relationships: &mut SlideRelationships) -> Option<String> {
        Some(match link {
            Link::External(url, _) => {
                let id = relationships.add_external("hyperlink", url);
                format!("<a:hlinkClick r:id=\"rId{id}\" />")
            }
            Link::Slide(slide) => {
                let number = self.numbers.get(slide)?;
                let id = relationships.add("slide", &format!("slide{number}.xml"));
                format!("<a:hlinkClick r:id=\"rId{id}\" action=\"ppaction://hlinksldjump\" />")
            }
        })
    }

    fn slide(&mut self, slide: &Slide, number: usize, notes: &mut usize) -> Result<(), String> {
        let name = match &slide.layout {
            Layout::Metadata { .. } => "Title Slide",
            Layout::Section(_) => "Section Header",
            Layout::Content(..) => "Title and Content",
            Layout::TwoColumn(..) => "Two Content",
            Layout::Comparison(..) => "Comparison",
            Layout::Captioned(..) => "Content with Caption",
            Layout::Blank => "Blank",
        };
        let layout = self.reference.layout(name)?.clone();
        let has_notes = !slide.notes.is_empty();
        let mut relationships = SlideRelationships::new();
        relationships.add("slideLayout", &format!("../slideLayouts/{}", layout.file));
        if has_notes {
            *notes += 1;
            let target = format!("../notesSlides/notesSlide{notes}.xml");
            relationships.add("notesSlide", &target);
        }
        let background = match &slide.background {
            Some(source) => self.image(source)?,
            None => None,
        };
        let background = match background {
            Some(index) => {
                let id = relationships.add_image(&self.media[index].file);
                format!(
                    "<p:bg><p:bgPr><a:blipFill dpi=\"0\" rotWithShape=\"1\"><a:blip r:embed=\"rId{id}\"><a:lum /></a:blip><a:srcRect /><a:stretch><a:fillRect{} /></a:stretch></a:blipFill><a:effectsLst /></p:bgPr></p:bg>",
                    self.background_inset(index)
                )
            }
            None => String::new(),
        };
        let mut shapes = SlideShapes::new(self, &layout, &mut relationships);
        shapes.layout(&slide.layout)?;
        let (mut content, animated) = shapes.finish();
        let timing = timing::timing(&animated);
        // A slide can be most of the document, so its content is not copied.
        content.insert_str(
            0,
            &format!(
                "{DECLARATION}<p:sld {NAMESPACES}><p:cSld>{background}<p:spTree>{}",
                layout.tree
            ),
        );
        content.push_str(&format!("</p:spTree></p:cSld>{timing}</p:sld>"));
        self.add(format!("ppt/slides/slide{number}.xml"), content);
        self.parts.insert(
            format!("ppt/slides/_rels/slide{number}.xml.rels"),
            relationships_part(&relationships.into_entries()),
        );
        if has_notes {
            self.notes_page(slide, number, *notes, &layout);
        }
        Ok(())
    }

    /// How far a background image reaches beyond the slide, in thousandths of
    /// a percent, so that it covers the slide without being distorted.
    fn background_inset(&self, index: usize) -> String {
        let image = self.media[index].aspect_ratio;
        let (slide_width, slide_height) = self.reference.slide_size;
        let slide = slide_width / slide_height;
        if image > slide {
            let inset = ((image / slide - 1.0) * 50.0).trunc() as i64;
            format!(" l=\"{0}\" r=\"{0}\"", -inset * 1000)
        } else {
            let inset = ((slide / image - 1.0) * 50.0).trunc() as i64;
            format!(" t=\"{0}\" b=\"{0}\"", -inset * 1000)
        }
    }

    fn notes_page(
        &mut self,
        slide: &Slide,
        number: usize,
        page: usize,
        layout: &reference::SlideLayout,
    ) {
        // Speaker notes have no links, so nothing is added to these.
        let mut unused = SlideRelationships::new();
        let mut shapes = SlideShapes::new(self, layout, &mut unused);
        let text: String = slide
            .notes
            .iter()
            .map(|paragraph| shapes.paragraph(paragraph))
            .collect();
        let text = shapes::with_alternative(format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes Placeholder 2\" /><p:cNvSpPr><a:spLocks noGrp=\"1\" /></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\" /></p:nvPr></p:nvSpPr><p:spPr /><p:txBody><a:bodyPr /><a:lstStyle />{text}</p:txBody></p:sp>"
        ));
        let field = escape(&self.reference.number_field);
        self.add(
            format!("ppt/notesSlides/notesSlide{page}.xml"),
            format!(
                concat!(
                    "{declaration}<p:notes {namespaces}><p:cSld><p:spTree>{tree}",
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\" /><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\" /></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\" /></p:nvPr></p:nvSpPr><p:spPr /></p:sp>",
                    "{text}",
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"4\" name=\"Slide Number Placeholder 3\" /><p:cNvSpPr><a:spLocks noGrp=\"1\" /></p:cNvSpPr><p:nvPr><p:ph type=\"sldNum\" sz=\"quarter\" idx=\"10\" /></p:nvPr></p:nvSpPr><p:spPr /><p:txBody><a:bodyPr /><a:lstStyle /><a:p><a:fld id=\"{field}\" type=\"slidenum\"><a:rPr lang=\"en-US\" /><a:t>{number}</a:t></a:fld><a:endParaRPr lang=\"en-US\" /></a:p></p:txBody></p:sp>",
                    "</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping /></p:clrMapOvr></p:notes>",
                ),
                declaration = DECLARATION,
                namespaces = NAMESPACES,
                tree = EMPTY_TREE,
                text = text,
                field = field,
                number = number,
            ),
        );
        let entries = format!(
            "<Relationship Id=\"rId2\" Type=\"{OFFICE}/slide\" Target=\"../slides/slide{number}.xml\" /><Relationship Id=\"rId1\" Type=\"{OFFICE}/notesMaster\" Target=\"../notesMasters/notesMaster1.xml\" />"
        );
        self.parts.insert(
            format!("ppt/notesSlides/_rels/notesSlide{page}.xml.rels"),
            relationships_part(&entries),
        );
    }

    fn package(&mut self, slides: usize, notes: usize) -> Result<(), String> {
        for (name, content) in &self.reference.parts {
            let is_notes = name.starts_with("ppt/notesMasters/");
            if name.contains("presentation.xml") || (is_notes && notes == 0) {
                continue;
            }
            // Pandoc writes these parts anew and copies the others.
            let is_rewritten = matches!(
                name.as_str(),
                "ppt/slideMasters/slideMaster1.xml"
                    | "ppt/slideMasters/_rels/slideMaster1.xml.rels"
                    | "ppt/viewProps.xml"
            );
            let content = match std::str::from_utf8(content) {
                Ok(text) if is_rewritten => without_last_view(&redeclared(text)).into_bytes(),
                _ => content.clone(),
            };
            self.parts.insert(name.clone(), content);
        }
        for media in &self.media {
            self.parts
                .insert(format!("ppt/media/{}", media.file), media.bytes.to_vec());
        }
        self.presentation(slides, notes > 0)?;
        self.add("docProps/core.xml", self.core_properties());
        self.add("docProps/custom.xml", self.custom_properties());
        let package = [
            ("officeDocument", OFFICE, "ppt/presentation.xml"),
            (
                "metadata/core-properties",
                RELATIONSHIPS,
                "docProps/core.xml",
            ),
            (
                "metadata/extended-properties",
                RELATIONSHIPS,
                "docProps/app.xml",
            ),
            ("custom-properties", OFFICE, "docProps/custom.xml"),
        ];
        let entries: String = package
            .iter()
            .enumerate()
            .map(|(index, (kind, base, target))| {
                format!(
                    "<Relationship Id=\"rId{}\" Type=\"{base}/{kind}\" Target=\"{target}\" />",
                    index + 1
                )
            })
            .collect();
        self.parts
            .insert("_rels/.rels".into(), relationships_part(&entries));
        let types = self.content_types();
        self.add("[Content_Types].xml", types);
        Ok(())
    }

    /// The presentation part. Slides and the notes master go between the slide
    /// master and what else the reference document relates to.
    fn presentation(&mut self, slides: usize, has_notes: bool) -> Result<(), String> {
        let number = |id: &str| id.strip_prefix("rId")?.parse::<usize>().ok();
        let kept: Vec<_> = self
            .reference
            .presentation_relationships
            .iter()
            .filter(|relationship| {
                !["/slide", "/notesMaster"]
                    .iter()
                    .any(|kind| relationship.kind.ends_with(kind))
            })
            .filter_map(|relationship| Some((number(&relationship.id)?, relationship)))
            .collect();
        let last_master = self
            .reference
            .presentation
            .iter()
            .filter(|child| child.name == "sldMasterIdLst")
            .flat_map(|child| related_ids(&child.source))
            .filter_map(number)
            .max()
            .unwrap_or(1);
        let first = kept
            .iter()
            .map(|(number, _)| *number)
            .filter(|number| *number > last_master)
            .min()
            .unwrap_or(last_master);
        let first_slide = relationship_offset(last_master, 1)?;
        let notes_id = relationship_offset(first_slide, slides)?;
        let moved = |number: usize| {
            if number <= last_master {
                Ok(number)
            } else {
                let base = relationship_offset(notes_id, usize::from(has_notes))?;
                relationship_offset(base, number.saturating_sub(first))
            }
        };
        // The generated slide relationship IDs end before `notes_id`.
        let mut entries: String = (1..=slides)
            .map(|slide| {
                format!(
                    "<Relationship Id=\"rId{}\" Type=\"{OFFICE}/slide\" Target=\"slides/slide{slide}.xml\" />",
                    last_master + slide
                )
            })
            .collect();
        if has_notes {
            entries.push_str(&format!(
                "<Relationship Id=\"rId{notes_id}\" Type=\"{OFFICE}/notesMaster\" Target=\"notesMasters/notesMaster1.xml\" />"
            ));
        }
        for (number, relationship) in &kept {
            entries.push_str(&format!(
                "<Relationship Id=\"rId{}\" Type=\"{}\" Target=\"{}\" />",
                moved(*number)?,
                relationship.kind,
                relationship.target
            ));
        }
        self.parts.insert(
            "ppt/_rels/presentation.xml.rels".into(),
            relationships_part(&entries),
        );

        let slide_list: String = (0..slides)
            .map(|slide| {
                format!(
                    "<p:sldId id=\"{}\" r:id=\"rId{}\" />",
                    FIRST_SLIDE_ID + slide,
                    first_slide + slide
                )
            })
            .collect();
        let slide_list = format!("<p:sldIdLst>{slide_list}</p:sldIdLst>");
        let mut content = format!("{DECLARATION}{}", self.reference.presentation_root);
        for child in &self.reference.presentation {
            if matches!(
                child.name.as_str(),
                "notesMasterIdLst" | "handoutMasterIdLst" | "sldIdLst"
            ) {
                continue;
            }
            content.push_str(&renumbered(&child.source, |id| {
                number(id)
                    .map(|number| moved(number).map(|id| format!("rId{id}")))
                    .transpose()
            })?);
            if child.name == "sldMasterIdLst" {
                if has_notes {
                    content.push_str(&format!(
                        "<p:notesMasterIdLst><p:notesMasterId r:id=\"rId{notes_id}\" /></p:notesMasterIdLst>"
                    ));
                }
                content.push_str(&slide_list);
            }
        }
        content.push_str("</p:presentation>");
        self.add("ppt/presentation.xml", content);
        Ok(())
    }

    fn content_types(&self) -> String {
        const MAIN: &str = "application/vnd.openxmlformats-officedocument.";
        let mut defaults = vec![
            ("xml", "application/xml"),
            (
                "rels",
                "application/vnd.openxmlformats-package.relationships+xml",
            ),
        ];
        let own = self
            .media
            .iter()
            .map(|media| (media.file.as_str(), media.media_type.as_str()));
        let inherited = self.reference.parts.keys().filter_map(|name| {
            let file = name.strip_prefix("ppt/media/")?;
            Some((file, crate::docx::reader::media_type(file)?))
        });
        for (file, media_type) in own.chain(inherited) {
            if let Some((_, extension)) = file.rsplit_once('.')
                && defaults.iter().all(|(known, _)| *known != extension)
            {
                defaults.push((extension, media_type));
            }
        }
        if self
            .reference
            .parts
            .keys()
            .any(|name| name.ends_with(".fntdata"))
        {
            defaults.push(("fntdata", "application/x-fontdata"));
        }
        let numbered = |prefix: &str| {
            (1..)
                .map(|number| format!("{prefix}{number}.xml"))
                .take_while(|name| self.parts.contains_key(name))
                .collect::<Vec<_>>()
        };
        let within = |directory: &str| {
            self.parts
                .keys()
                .filter(|name| {
                    name.strip_prefix(directory)
                        .is_some_and(|file| !file.contains('/') && file.ends_with(".xml"))
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        let presentation = |kind: &str| format!("{MAIN}presentationml.{kind}+xml");
        let single = |name: &str, kind: String| (vec![name.to_owned()], kind);
        let groups = [
            single("docProps/app.xml", format!("{MAIN}extended-properties+xml")),
            (
                self.reference.layout_parts.clone(),
                presentation("slideLayout"),
            ),
            (within("ppt/slideMasters/"), presentation("slideMaster")),
            (within("ppt/theme/"), format!("{MAIN}theme+xml")),
            single("ppt/presProps.xml", presentation("presProps")),
            single("ppt/tableStyles.xml", presentation("tableStyles")),
            (within("ppt/notesMasters/"), presentation("notesMaster")),
            single(
                "docProps/core.xml",
                "application/vnd.openxmlformats-package.core-properties+xml".to_owned(),
            ),
            single(
                "docProps/custom.xml",
                format!("{MAIN}custom-properties+xml"),
            ),
            single("ppt/presentation.xml", presentation("presentation.main")),
            single("ppt/viewProps.xml", presentation("viewProps")),
            (numbered("ppt/slides/slide"), presentation("slide")),
            (
                numbered("ppt/notesSlides/notesSlide"),
                presentation("notesSlide"),
            ),
        ];
        let mut output: String = defaults
            .iter()
            .map(|(extension, kind)| {
                format!(
                    "<Default Extension=\"{}\" ContentType=\"{}\" />",
                    escape(extension),
                    escape(kind)
                )
            })
            .collect();
        for (names, kind) in groups {
            for name in names {
                output.push_str(&format!(
                    "<Override PartName=\"/{}\" ContentType=\"{kind}\" />",
                    escape(&name)
                ));
            }
        }
        format!(
            "{DECLARATION}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">{output}</Types>"
        )
    }

    fn metadata(&self, key: &str) -> Option<&MetaValue> {
        self.document.metadata.get(key)
    }

    fn core_properties(&self) -> String {
        let authors = self.metadata("author").map(authors).unwrap_or_default();
        let mut output = format!(
            "{DECLARATION}<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:title>{}</dc:title><dc:creator>{}</dc:creator>",
            escape(
                &self
                    .metadata("title")
                    .map(formatted_text)
                    .unwrap_or_default()
            ),
            escape(&authors),
        );
        let keywords = self
            .metadata("keywords")
            .map(|value| keywords(value, formatted_text))
            .unwrap_or_default();
        output.push_str(&format!("<cp:keywords>{}</cp:keywords>", escape(&keywords)));
        for (key, tag) in [
            ("subject", "dc:subject"),
            ("description", "dc:description"),
            ("category", "cp:category"),
            ("lang", "dc:language"),
        ] {
            let text = match self.metadata(key) {
                Some(MetaValue::Blocks(blocks)) if key == "description" => description(blocks),
                Some(MetaValue::Bool(_) | MetaValue::List(_) | MetaValue::Map(_))
                    if key == "description" =>
                {
                    continue;
                }
                Some(value) if key != "description" => formatted_text(value),
                Some(value) => metadata_text(value),
                None => continue,
            };
            output.push_str(&format!("<{tag}>{}</{tag}>", escape(&text)));
        }
        let timestamp = utc_timestamp();
        output.push_str(&format!(
            "<dcterms:created xsi:type=\"dcterms:W3CDTF\">{timestamp}</dcterms:created><dcterms:modified xsi:type=\"dcterms:W3CDTF\">{timestamp}</dcterms:modified></cp:coreProperties>"
        ));
        output
    }

    fn custom_properties(&self) -> String {
        const CORE: [&str; 7] = [
            "title",
            "author",
            "keywords",
            "description",
            "subject",
            "lang",
            "category",
        ];
        let properties: String = self
            .document
            .metadata
            .iter()
            .filter(|(key, _)| !CORE.contains(&key.as_str()))
            .enumerate()
            .map(|(index, (key, value))| {
                format!(
                    "<property fmtid=\"{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}\" pid=\"{}\" name=\"{}\"><vt:lpwstr>{}</vt:lpwstr></property>",
                    index + 2,
                    escape(key),
                    escape(&metadata_text(value))
                )
            })
            .collect();
        format!(
            "{DECLARATION}<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties\" xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">{properties}</Properties>"
        )
    }
}

/// The same document under the writer's own XML declaration.
fn redeclared(source: &str) -> String {
    let source = source.trim_start_matches('\u{feff}');
    let content = match source.strip_prefix("<?xml") {
        Some(rest) => rest.split_once("?>").map_or(rest, |(_, content)| content),
        None => source,
    };
    format!("{DECLARATION}{}", content.trim_start())
}

/// View properties open in the normal view, whatever was open last.
fn without_last_view(source: &str) -> String {
    let root_end = source.find("<p:viewPr").and_then(|start| {
        let end = source[start..].find('>')?;
        Some(start + end)
    });
    let attribute = root_end.and_then(|end| {
        let start = source[..end].find(" lastView=")?;
        let value = start + " lastView=".len();
        let quote = source[value..].chars().next()?;
        let length = source[value + 1..end].find(quote)?;
        Some(start..value + length + 2)
    });
    let mut output = source.to_owned();
    if let Some(attribute) = attribute {
        output.replace_range(attribute, "");
    }
    output
}

/// The relationships that `r:id` attributes name.
fn related_ids(source: &str) -> impl Iterator<Item = &str> {
    source
        .split("r:id=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
}

fn relationship_offset(number: usize, offset: usize) -> Result<usize, String> {
    number
        .checked_add(offset)
        .ok_or_else(|| "reference relationship numbering exceeds the supported range".to_owned())
}

/// Replace the relationship that each `r:id` attribute names.
fn renumbered(
    source: &str,
    replace: impl Fn(&str) -> Result<Option<String>, String>,
) -> Result<String, String> {
    const ATTRIBUTE: &str = "r:id=\"";
    let mut output = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find(ATTRIBUTE) {
        let (head, tail) = rest.split_at(start + ATTRIBUTE.len());
        output.push_str(head);
        let end = tail.find('"').unwrap_or(tail.len());
        let id = &tail[..end];
        match replace(id)? {
            Some(id) => output.push_str(&id),
            None => output.push_str(id),
        }
        rest = &tail[end..];
    }
    output.push_str(rest);
    Ok(output)
}

/// The end of a file name for the kind of image that the data are.
fn content_extension(bytes: &[u8]) -> &'static str {
    let is_svg = || {
        let start = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).into_owned();
        start.trim_start().starts_with('<') && start.contains("<svg")
    };
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => ".png",
        [b'G', b'I', b'F', b'8', ..] => ".gif",
        [0xff, 0xd8, 0xff, ..] => ".jpeg",
        [b'%', b'P', b'D', b'F', ..] => ".pdf",
        [b'%', b'!', b'P', b'S', ..] => ".eps",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => ".webp",
        [b'I', b'I', b'*', 0, ..] | [b'M', b'M', 0, b'*', ..] => ".tiff",
        _ if bytes.get(40..44) == Some(b" EMF") => ".emf",
        _ if is_svg() => ".svg",
        _ => "",
    }
}
