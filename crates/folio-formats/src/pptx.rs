//! Bounded PresentationML input reader. The typed part model deliberately keeps package
//! relationships separate from the AST projection so later writers can reuse it.
use crate::{
    office_package::{OfficePackage, RelationshipTarget},
    package::PackageLimits,
    registry::{FormatError, FormatOptions, Reader},
};
use folio_core::{
    model::{Attr, Block, Document, Inline},
    resource::ConversionContext,
};
use quick_xml::{Reader as XmlReader, events::Event};
use std::io::Cursor;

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

fn slide_text(xml: &[u8]) -> Result<Vec<SlideParagraph>, FormatError> {
    let mut reader = XmlReader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut in_text = false;
    let mut current = String::new();
    let mut current_paragraph_level = 0usize;
    let mut current_list_level = None;
    let mut paragraphs = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == b"p" => {
                current.clear();
                current_paragraph_level = 0;
                current_list_level = None;
            }
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == b"pPr" => {
                current_paragraph_level = attr_value(&e, b"lvl")
                    .and_then(|level| level.parse::<usize>().ok())
                    .unwrap_or(0);
            }
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == b"t" => in_text = true,
            Ok(Event::Start(e) | Event::Empty(e)) if local_name(e.name().as_ref()) == b"buChar" => {
                if current_paragraph_level > MAX_BULLET_LEVEL {
                    return Err(FormatError::new(
                        "pptx",
                        format!("bullet level exceeds the supported maximum {MAX_BULLET_LEVEL}"),
                    ));
                }
                current_list_level = Some(current_paragraph_level);
            }
            Ok(Event::Text(t)) if in_text => current.push_str(&t.decode().map_err(fail)?),
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"t" => in_text = false,
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"p" => {
                let words = current.split_whitespace().collect::<Vec<_>>();
                if !words.is_empty() {
                    let mut inlines = Vec::with_capacity(words.len() * 2 - 1);
                    for (index, word) in words.into_iter().enumerate() {
                        if index > 0 {
                            inlines.push(Inline::Space);
                        }
                        inlines.push(Inline::Str(word.to_owned()));
                    }
                    paragraphs.push(SlideParagraph {
                        inlines,
                        bullet_level: current_list_level,
                    });
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(fail(e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(paragraphs)
}

fn slide_blocks(paragraphs: Vec<SlideParagraph>) -> Vec<Block> {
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
    while index < paragraphs.len() {
        match paragraphs[index].bullet_level {
            Some(level) => blocks.push(list_at_level(&paragraphs, &mut index, level)),
            None => {
                blocks.push(Block::Para(paragraphs[index].inlines.clone()));
                index += 1;
            }
        }
    }
    blocks
}

fn read(source: &[u8], context: &ConversionContext) -> Result<Document, FormatError> {
    let limits = PackageLimits {
        max_members: context.max_package_members(),
        max_member_bytes: context.max_input_bytes(),
        max_total_bytes: context.max_package_bytes(),
        max_xml_depth: context.max_xml_depth(),
        ..PackageLimits::default()
    };
    let mut package = OfficePackage::open(Cursor::new(source), limits).map_err(fail)?;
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
        parts.slides.push(SlidePart {
            part_name: path,
            relationship_id: id,
            notes: None,
            layout: None,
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
        let xml = package.read_part(&slide.part_name).map_err(fail)?;
        document.blocks.extend(slide_blocks(slide_text(&xml)?));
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
        let context = ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let document = read(&minimal_package(), &context).unwrap();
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
        let context = ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let valid = minimal_package();
        assert!(read(&valid[..valid.len() / 2], &context).is_err());
        assert!(read(b"not an OPC archive", &context).is_err());
    }

    #[test]
    fn slide_order_comes_from_presentation_list_not_part_names() {
        let xml = br#"<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldIdLst><p:sldId id="3" r:id="slideB"/><p:sldId id="4" r:id="slideA"/></p:sldIdLst></p:presentation>"#;
        assert_eq!(parse_slide_order(xml).unwrap(), ["slideB", "slideA"]);
    }

    #[test]
    fn text_frames_become_ordered_paragraphs() {
        let xml = br#"<p:spTree xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:p><a:r><a:t>First</a:t></a:r></a:p><a:p><a:r><a:t>Second</a:t></a:r></a:p></p:spTree>"#;
        let actual = slide_text(xml).unwrap();
        assert_eq!(
            actual,
            vec![
                SlideParagraph {
                    inlines: vec![Inline::Str("First".into())],
                    bullet_level: None,
                },
                SlideParagraph {
                    inlines: vec![Inline::Str("Second".into())],
                    bullet_level: None,
                },
            ]
        );
    }

    #[test]
    fn nested_bullet_paragraphs_preserve_their_list_levels() {
        let xml = br#"<p:spTree xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:p><a:pPr lvl="0"><a:buChar char="&#8226;"/></a:pPr><a:r><a:t>First</a:t></a:r></a:p><a:p><a:pPr lvl="1"><a:buChar char="&#8226;"/></a:pPr><a:r><a:t>Nested</a:t></a:r></a:p><a:p><a:pPr lvl="0"><a:buChar char="&#8226;"/></a:pPr><a:r><a:t>Second</a:t></a:r></a:p></p:spTree>"#;
        assert_eq!(
            slide_blocks(slide_text(xml).unwrap()),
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
    fn bullet_level_is_bounded_before_recursive_projection() {
        let xml = br#"<p:spTree xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:p><a:pPr lvl="9"><a:buChar char="&#8226;"/></a:pPr><a:r><a:t>Too deep</a:t></a:r></a:p></p:spTree>"#;
        assert!(slide_text(xml).is_err());
    }
}
