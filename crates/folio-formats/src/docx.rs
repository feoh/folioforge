//! Conservative DOCX text reader. Unsupported Word constructs fail rather than disappear.
use crate::{
    office_package::OfficePackage,
    package::PackageLimits,
    registry::{FormatError, FormatOptions, Reader},
};
use folio_core::{
    model::{Block, Document, Inline},
    resource::ConversionContext,
};
use quick_xml::{NsReader, events::Event, name::ResolveResult};
use std::io::Cursor;

const WORD_NS: &[u8] = b"http://schemas.openxmlformats.org/wordprocessingml/2006/main";

pub struct DocxReader;

impl Reader for DocxReader {
    fn supports_extension(&self, name: &str) -> bool {
        name == "docx"
    }

    fn read(
        &self,
        source: &[u8],
        _options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context
            .check_input_size(source.len())
            .map_err(|error| FormatError::new("docx", error.message))?;
        read(source, context)
    }
}

fn append_text(paragraph: &mut Vec<Inline>, text: &str) {
    let mut words = text.split_whitespace().peekable();
    while let Some(word) = words.next() {
        paragraph.push(Inline::Str(word.to_owned()));
        if words.peek().is_some() {
            paragraph.push(Inline::Space);
        }
    }
}

fn unsupported(name: &[u8]) -> FormatError {
    FormatError::new(
        "docx",
        format!(
            "unsupported Word construct: {}",
            String::from_utf8_lossy(name)
        ),
    )
}

fn read(source: &[u8], context: &ConversionContext) -> Result<Document, FormatError> {
    let limits = PackageLimits {
        max_members: context.max_package_members(),
        max_member_bytes: context.max_input_bytes(),
        max_total_bytes: context.max_package_bytes(),
        max_xml_depth: context.max_xml_depth(),
        ..PackageLimits::default()
    };
    let mut package = OfficePackage::open(Cursor::new(source), limits)
        .map_err(|error| FormatError::new("docx", error.to_string()))?;
    let main = package
        .office_document()
        .map_err(|error| FormatError::new("docx", error.to_string()))?
        .to_owned();
    if package.relationships("").is_some_and(|relationships| {
        relationships.values().any(|relationship| {
            relationship.relationship_type.ends_with("/core-properties")
                || relationship
                    .relationship_type
                    .ends_with("/extended-properties")
        })
    }) {
        return Err(FormatError::new(
            "docx",
            "document properties are not yet mapped into the document model",
        ));
    }
    let xml = package
        .read_part(&main)
        .map_err(|error| FormatError::new("docx", error.to_string()))?;
    let mut reader = NsReader::from_reader(xml.as_slice());
    let mut buffer = Vec::new();
    let mut document = Document {
        api_version: vec![1, 23, 1, 2],
        ..Document::empty()
    };
    let mut blocks = Vec::new();
    let mut paragraph: Option<Vec<Inline>> = None;
    let mut run = false;
    let mut text_depth = 0usize;
    let mut document_root = false;
    let mut saw_document_root = false;
    let mut saw_body = false;
    loop {
        buffer.clear();
        match reader.read_resolved_event_into(&mut buffer) {
            Ok((ResolveResult::Bound(namespace), Event::Empty(element)))
                if namespace.as_ref() == WORD_NS =>
            {
                match element.local_name().as_ref() {
                    b"body" => saw_body = true,
                    b"p" => {}
                    b"pPr" | b"rPr" => return Err(unsupported(element.local_name().as_ref())),
                    b"r" | b"sectPr" => {}
                    b"tab" | b"br" if paragraph.is_some() => paragraph
                        .as_mut()
                        .expect("paragraph exists")
                        .push(if element.local_name().as_ref() == b"br" {
                            Inline::LineBreak
                        } else {
                            Inline::Space
                        }),
                    b"tbl" | b"drawing" | b"pict" | b"object" | b"hyperlink"
                    | b"footnoteReference" | b"endnoteReference" | b"commentRangeStart"
                    | b"commentRangeEnd" | b"ins" | b"del" | b"numPr" | b"sdt" => {
                        return Err(unsupported(element.local_name().as_ref()));
                    }
                    name if paragraph.is_some() => return Err(unsupported(name)),
                    _ => {}
                }
            }
            Ok((ResolveResult::Bound(namespace), Event::Start(element)))
                if namespace.as_ref() == WORD_NS =>
            {
                let name = element.local_name();
                match name.as_ref() {
                    b"document" => {
                        document_root = true;
                        saw_document_root = true;
                    }
                    b"body" => saw_body = true,
                    b"pPr" | b"rPr" => return Err(unsupported(name.as_ref())),
                    b"sectPr" => {}
                    b"p" => {
                        if paragraph.is_some() {
                            return Err(FormatError::new("docx", "nested Word paragraph"));
                        }
                        paragraph = Some(Vec::new());
                    }
                    b"r" => run = true,
                    b"t" if paragraph.is_some() && run => text_depth += 1,
                    b"tab" | b"br" if paragraph.is_some() => {
                        paragraph.as_mut().expect("paragraph exists").push(
                            if name.as_ref() == b"br" {
                                Inline::LineBreak
                            } else {
                                Inline::Space
                            },
                        );
                    }
                    b"tbl" | b"drawing" | b"pict" | b"object" | b"hyperlink"
                    | b"footnoteReference" | b"endnoteReference" | b"commentRangeStart"
                    | b"commentRangeEnd" | b"ins" | b"del" | b"numPr" | b"sdt" => {
                        return Err(unsupported(name.as_ref()));
                    }
                    _ => {
                        if paragraph.is_some() {
                            return Err(unsupported(name.as_ref()));
                        }
                    }
                }
            }
            Ok((_, Event::Text(text))) if text_depth > 0 => {
                let value = text
                    .decode()
                    .map_err(|error| FormatError::new("docx", error.to_string()))?;
                append_text(paragraph.as_mut().expect("text is in paragraph"), &value);
            }
            Ok((ResolveResult::Bound(namespace), Event::End(element)))
                if namespace.as_ref() == WORD_NS =>
            {
                match element.local_name().as_ref() {
                    b"t" => text_depth = text_depth.saturating_sub(1),
                    b"r" => run = false,
                    b"p" => {
                        let content = paragraph.take().ok_or_else(|| {
                            FormatError::new("docx", "paragraph end without start")
                        })?;
                        if !content.is_empty() {
                            blocks.push(Block::Para(content));
                        }
                    }
                    b"document" => document_root = false,
                    _ => {}
                }
            }
            Ok((_, Event::DocType(_))) => {
                return Err(FormatError::new(
                    "docx",
                    "DOCTYPE declarations are not accepted",
                ));
            }
            Ok((_, Event::Eof)) => break,
            Ok(_) => {}
            Err(error) => return Err(FormatError::new("docx", error.to_string())),
        }
    }
    if !saw_document_root || document_root || !saw_body {
        return Err(FormatError::new(
            "docx",
            "main Word document has no document body",
        ));
    }
    document.blocks = blocks;
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::resource::ResourceOptions;
    use std::path::PathBuf;

    fn test_context() -> ConversionContext {
        ConversionContext::new(ResourceOptions {
            input_base: PathBuf::from("/tmp"),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: Default::default(),
            source: Some("docx-test.docx".into()),
        })
        .unwrap()
    }

    fn test_package(document_xml: &str, root_relationships: &str) -> Vec<u8> {
        let members = std::collections::BTreeMap::from([
            ("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_vec()),
            ("_rels/.rels".into(), root_relationships.as_bytes().to_vec()),
            ("word/document.xml".into(), document_xml.as_bytes().to_vec()),
        ]);
        crate::package::write_deterministic(&members).unwrap()
    }

    #[test]
    fn maps_empty_paragraph_tabs_and_line_breaks() {
        let bytes = include_bytes!("../../../tests/compat/docx/reader/ordinary-probe.docx");
        let document = DocxReader
            .read(bytes, &FormatOptions::default(), &mut test_context())
            .unwrap();
        assert_eq!(document.blocks.len(), 2);
        assert!(
            matches!(document.blocks[1], Block::Para(ref inlines) if inlines.contains(&Inline::LineBreak))
        );
    }

    #[test]
    fn rejects_empty_paragraph_and_run_properties() {
        let relationship = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        for property in ["<w:pPr/>", "<w:rPr/>"] {
            let xml = format!(
                r#"<w:document xmlns:w="{}"><w:body><w:p>{property}<w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"#,
                std::str::from_utf8(WORD_NS).unwrap()
            );
            let bytes = test_package(&xml, relationship);
            let error = DocxReader
                .read(&bytes, &FormatOptions::default(), &mut test_context())
                .unwrap_err();
            assert!(error.message.contains("unsupported Word construct"));
        }
    }

    #[test]
    fn rejects_missing_body() {
        let relationship = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        let bytes = test_package(
            &format!(
                r#"<w:document xmlns:w="{}"/>"#,
                std::str::from_utf8(WORD_NS).unwrap()
            ),
            relationship,
        );
        let error = DocxReader
            .read(&bytes, &FormatOptions::default(), &mut test_context())
            .unwrap_err();
        assert!(error.message.contains("no document body"));
    }

    #[test]
    fn rejects_core_and_extended_properties_explicitly() {
        let xml = format!(
            r#"<w:document xmlns:w="{}"><w:body/></w:document>"#,
            std::str::from_utf8(WORD_NS).unwrap()
        );
        for suffix in ["core-properties", "extended-properties"] {
            let relationship = format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/{suffix}" Target="docProps/props.xml"/></Relationships>"#
            );
            let members = std::collections::BTreeMap::from([
                ("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/docProps/props.xml" ContentType="application/xml"/></Types>"#.to_vec()),
                ("_rels/.rels".into(), relationship.into_bytes()),
                ("word/document.xml".into(), xml.as_bytes().to_vec()),
                ("docProps/props.xml".into(), b"<properties/>".to_vec()),
            ]);
            let bytes = crate::package::write_deterministic(&members).unwrap();
            let error = DocxReader
                .read(&bytes, &FormatOptions::default(), &mut test_context())
                .unwrap_err();
            assert!(
                error
                    .message
                    .contains("document properties are not yet mapped")
            );
        }
    }

    #[test]
    fn rejects_tracked_changes_instead_of_dropping_them() {
        let bytes = include_bytes!("../../../tests/compat/docx/reader/revision-policy.docx");
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: PathBuf::from("/tmp"),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: Default::default(),
            source: Some("revision-policy.docx".into()),
        })
        .unwrap();
        let error = DocxReader
            .read(bytes, &FormatOptions::default(), &mut context)
            .unwrap_err();
        assert!(error.message.contains("unsupported Word construct: ins"));
    }
}
