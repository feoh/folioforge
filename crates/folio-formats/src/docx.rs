//! Conservative DOCX text reader. Unsupported Word constructs fail rather than disappear.
use crate::{
    office_package::OfficePackage,
    package::PackageLimits,
    registry::{FormatError, FormatOptions, Reader, TrackChanges},
};
use folio_core::{
    model::{Attr, Block, Document, Inline},
    resource::ConversionContext,
};
use quick_xml::{
    NsReader,
    events::{BytesStart, Event},
    name::ResolveResult,
};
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
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context
            .check_input_size(source.len())
            .map_err(|error| FormatError::new("docx", error.message))?;
        read(source, options.track_changes, context)
    }
}

fn is_word_parent(stack: &[(Vec<u8>, Vec<u8>, Vec<u8>)], local_name: &[u8]) -> bool {
    stack.last().is_some_and(|(_, namespace, local)| {
        namespace.as_slice() == WORD_NS && local.as_slice() == local_name
    })
}

fn append_text(paragraph: &mut Vec<Inline>, text: &str) {
    let words: Vec<_> = text.split_whitespace().collect();
    if words.is_empty() {
        return;
    }
    if !paragraph.is_empty()
        && text.starts_with(char::is_whitespace)
        && !matches!(paragraph.last(), Some(Inline::Space))
    {
        paragraph.push(Inline::Space);
    }
    for (index, word) in words.iter().enumerate() {
        paragraph.push(Inline::Str((*word).to_owned()));
        if index + 1 < words.len() {
            paragraph.push(Inline::Space);
        }
    }
    if text.ends_with(char::is_whitespace) {
        paragraph.push(Inline::Space);
    }
}

fn reject_attribute_references(element: &BytesStart<'_>) -> Result<(), FormatError> {
    for attribute in element.attributes() {
        let attribute = attribute.map_err(|error| FormatError::new("docx", error.to_string()))?;
        if attribute.value.contains(&b'&') {
            return Err(FormatError::new(
                "docx",
                "XML references in attributes are not accepted",
            ));
        }
    }
    Ok(())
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

fn read(
    source: &[u8],
    track_changes: Option<TrackChanges>,
    context: &ConversionContext,
) -> Result<Document, FormatError> {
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
    let max_xml_depth = context.max_xml_depth();
    let mut reader = NsReader::from_reader(xml.as_slice());
    let mut element_stack: Vec<(Vec<u8>, Vec<u8>, Vec<u8>)> = Vec::new();
    let mut buffer = Vec::new();
    let mut document = Document {
        api_version: vec![1, 23, 1, 2],
        ..Document::empty()
    };
    let mut blocks = Vec::new();
    let mut paragraph: Option<Vec<Inline>> = None;
    let mut run = false;
    let mut text_depth = 0usize;
    let mut text_content = String::new();
    let mut revision: Option<(crate::word_parts::RevisionKind, usize, String)> = None;
    let mut document_root = false;
    let mut saw_document_root = false;
    let mut saw_body = false;
    loop {
        buffer.clear();
        match reader.read_resolved_event_into(&mut buffer) {
            Ok((ResolveResult::Bound(namespace), Event::Empty(element)))
                if namespace.as_ref() == WORD_NS =>
            {
                reject_attribute_references(&element)?;
                if element_stack.len().saturating_add(1) > max_xml_depth {
                    return Err(FormatError::new(
                        "docx",
                        "main Word document exceeds XML depth limit",
                    ));
                }
                match element.local_name().as_ref() {
                    b"body" => {
                        if !document_root
                            || !is_word_parent(&element_stack, b"document")
                            || saw_body
                        {
                            return Err(FormatError::new(
                                "docx",
                                "Word body is outside document root or duplicated",
                            ));
                        }
                        saw_body = true;
                    }
                    b"p" => {
                        if !saw_body || !is_word_parent(&element_stack, b"body") {
                            return Err(FormatError::new("docx", "Word paragraph is outside body"));
                        }
                    }
                    b"pPr" | b"rPr" => return Err(unsupported(element.local_name().as_ref())),
                    b"r" if paragraph.is_none() || run => {
                        return Err(FormatError::new("docx", "invalid Word run nesting"));
                    }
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
                reject_attribute_references(&element)?;
                if element_stack.len().saturating_add(1) > max_xml_depth {
                    return Err(FormatError::new(
                        "docx",
                        "main Word document exceeds XML depth limit",
                    ));
                }
                element_stack.push((
                    element.name().as_ref().to_vec(),
                    namespace.as_ref().to_vec(),
                    element.local_name().as_ref().to_vec(),
                ));
                let name = element.local_name();
                match name.as_ref() {
                    b"document" => {
                        if saw_document_root || !element_stack[..element_stack.len() - 1].is_empty()
                        {
                            return Err(FormatError::new(
                                "docx",
                                "invalid main Word document root",
                            ));
                        }
                        document_root = true;
                        saw_document_root = true;
                    }
                    b"body" => {
                        if !document_root
                            || !is_word_parent(
                                &element_stack[..element_stack.len() - 1],
                                b"document",
                            )
                            || saw_body
                        {
                            return Err(FormatError::new(
                                "docx",
                                "Word body is outside document root or duplicated",
                            ));
                        }
                        saw_body = true;
                    }
                    b"pPr" | b"rPr" => return Err(unsupported(name.as_ref())),
                    b"sectPr" => {}
                    b"p" => {
                        if !saw_body
                            || !is_word_parent(&element_stack[..element_stack.len() - 1], b"body")
                        {
                            return Err(FormatError::new("docx", "Word paragraph is outside body"));
                        }
                        if paragraph.is_some() {
                            return Err(FormatError::new("docx", "nested Word paragraph"));
                        }
                        paragraph = Some(Vec::new());
                    }
                    b"r" => {
                        if paragraph.is_none() || run {
                            return Err(FormatError::new("docx", "invalid Word run nesting"));
                        }
                        run = true;
                    }
                    b"t" | b"delText" if paragraph.is_some() && run => text_depth += 1,
                    b"tab" | b"br" if paragraph.is_some() => {
                        paragraph.as_mut().expect("paragraph exists").push(
                            if name.as_ref() == b"br" {
                                Inline::LineBreak
                            } else {
                                Inline::Space
                            },
                        );
                    }
                    b"ins" | b"del" | b"moveTo" | b"moveFrom"
                        if paragraph.is_some() && revision.is_none() =>
                    {
                        if track_changes.is_none() {
                            return Err(unsupported(name.as_ref()));
                        }
                        let kind = if matches!(name.as_ref(), b"ins" | b"moveTo") {
                            crate::word_parts::RevisionKind::Insertion
                        } else {
                            crate::word_parts::RevisionKind::Deletion
                        };
                        let author = element
                            .attributes()
                            .filter_map(Result::ok)
                            .find(|attribute| attribute.key.local_name().as_ref() == b"author")
                            .map(|attribute| String::from_utf8_lossy(&attribute.value).into_owned())
                            .unwrap_or_default();
                        revision = Some((kind, paragraph.as_ref().unwrap().len(), author));
                    }
                    b"tbl" | b"drawing" | b"pict" | b"object" | b"hyperlink"
                    | b"footnoteReference" | b"endnoteReference" | b"commentRangeStart"
                    | b"commentRangeEnd" | b"ins" | b"del" | b"moveTo" | b"moveFrom" | b"numPr"
                    | b"sdt" => {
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
                text_content.push_str(&value);
            }
            Ok((_, Event::CData(text))) if text_depth > 0 => {
                let value = text
                    .decode()
                    .map_err(|error| FormatError::new("docx", error.to_string()))?;
                text_content.push_str(&value);
            }
            Ok((_, Event::GeneralRef(reference))) => {
                if text_depth == 0 {
                    return Err(FormatError::new(
                        "docx",
                        "XML reference is outside Word text",
                    ));
                }
                let value = if let Some(character) = reference
                    .resolve_char_ref()
                    .map_err(|error| FormatError::new("docx", error.to_string()))?
                {
                    character.to_string()
                } else {
                    let name = reference
                        .decode()
                        .map_err(|error| FormatError::new("docx", error.to_string()))?;
                    quick_xml::escape::resolve_predefined_entity(&name)
                        .map(str::to_owned)
                        .ok_or_else(|| {
                            FormatError::new(
                                "docx",
                                format!("unsupported XML entity reference: &{name};"),
                            )
                        })?
                };
                text_content.push_str(&value);
            }
            Ok((ResolveResult::Bound(namespace), Event::End(element)))
                if namespace.as_ref() == WORD_NS =>
            {
                let ended_name = element.name().as_ref().to_vec();
                if element_stack.pop().map(|entry| entry.0).as_deref()
                    != Some(ended_name.as_slice())
                {
                    return Err(FormatError::new(
                        "docx",
                        "mismatched XML closing element in main Word document",
                    ));
                }
                match element.local_name().as_ref() {
                    b"t" | b"delText" => {
                        if text_depth == 0 {
                            return Err(FormatError::new("docx", "Word text end without start"));
                        }
                        text_depth -= 1;
                        let is_deleted_text = element.local_name().as_ref() == b"delText";
                        let included = revision.as_ref().is_none_or(|(kind, _, _)| {
                            track_changes.is_some_and(|mode| match mode {
                                TrackChanges::Accept => {
                                    *kind == crate::word_parts::RevisionKind::Insertion
                                }
                                TrackChanges::Reject => {
                                    *kind == crate::word_parts::RevisionKind::Deletion
                                }
                                TrackChanges::All => true,
                            })
                        });
                        if included
                            && (!is_deleted_text
                                || track_changes == Some(TrackChanges::All)
                                || track_changes == Some(TrackChanges::Reject))
                        {
                            append_text(
                                paragraph.as_mut().expect("text is in paragraph"),
                                &text_content,
                            );
                        }
                        text_content.clear();
                    }
                    b"ins" | b"del" | b"moveTo" | b"moveFrom" => {
                        let Some((kind, start, author)) = revision.take() else {
                            return Err(FormatError::new("docx", "revision end without start"));
                        };
                        if track_changes == Some(TrackChanges::All) {
                            let paragraph = paragraph.as_mut().expect("revision is in paragraph");
                            let content = paragraph.drain(start..).collect();
                            let mut attr = Attr::empty();
                            attr.classes.push(
                                match kind {
                                    crate::word_parts::RevisionKind::Insertion => "insertion",
                                    crate::word_parts::RevisionKind::Deletion => "deletion",
                                }
                                .into(),
                            );
                            if !author.is_empty() {
                                attr.key_values.push(("author".into(), author));
                            }
                            paragraph.push(Inline::Span(attr, content));
                        }
                    }
                    b"r" => {
                        if !run {
                            return Err(FormatError::new("docx", "Word run end without start"));
                        }
                        run = false;
                    }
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
            Ok((namespace, Event::Start(element))) => {
                reject_attribute_references(&element)?;
                if element_stack.len().saturating_add(1) > max_xml_depth {
                    return Err(FormatError::new(
                        "docx",
                        "main Word document exceeds XML depth limit",
                    ));
                }
                if paragraph.is_some() {
                    return Err(unsupported(element.local_name().as_ref()));
                }
                element_stack.push((
                    element.name().as_ref().to_vec(),
                    match namespace {
                        ResolveResult::Bound(uri) => uri.as_ref().to_vec(),
                        ResolveResult::Unbound | ResolveResult::Unknown(_) => Vec::new(),
                    },
                    element.local_name().as_ref().to_vec(),
                ));
            }
            Ok((_, Event::Empty(element))) => {
                reject_attribute_references(&element)?;
                if element_stack.len().saturating_add(1) > max_xml_depth {
                    return Err(FormatError::new(
                        "docx",
                        "main Word document exceeds XML depth limit",
                    ));
                }
                if paragraph.is_some() {
                    return Err(unsupported(element.local_name().as_ref()));
                }
            }
            Ok((_, Event::End(element))) => {
                if element_stack.pop().map(|entry| entry.0).as_deref()
                    != Some(element.name().as_ref())
                {
                    return Err(FormatError::new(
                        "docx",
                        "mismatched XML closing element in main Word document",
                    ));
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
    if !element_stack.is_empty() || paragraph.is_some() || run || text_depth != 0 {
        return Err(FormatError::new(
            "docx",
            "truncated main Word document structure",
        ));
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

    fn test_context() -> ConversionContext {
        ConversionContext::new(ResourceOptions {
            input_base: std::env::temp_dir(),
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
    fn accepts_empty_body_and_paragraph_in_valid_contexts() {
        let relationship = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        for (xml, expected_blocks) in [
            (
                format!(
                    r#"<w:document xmlns:w="{}"><w:body/></w:document>"#,
                    std::str::from_utf8(WORD_NS).unwrap()
                ),
                0,
            ),
            (
                format!(
                    r#"<w:document xmlns:w="{}"><w:body><w:p/></w:body></w:document>"#,
                    std::str::from_utf8(WORD_NS).unwrap()
                ),
                0,
            ),
        ] {
            let bytes = test_package(&xml, relationship);
            let document = DocxReader
                .read(&bytes, &FormatOptions::default(), &mut test_context())
                .unwrap();
            assert_eq!(document.blocks.len(), expected_blocks);
        }
    }

    #[test]
    fn rejects_empty_body_and_paragraph_outside_their_structural_context() {
        let relationship = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        let malformed = [
            format!(
                r#"<w:document xmlns:w="{}"><w:body><w:p><w:body/></w:p></w:body></w:document>"#,
                std::str::from_utf8(WORD_NS).unwrap()
            ),
            format!(
                r#"<w:document xmlns:w="{}"><w:p/></w:document>"#,
                std::str::from_utf8(WORD_NS).unwrap()
            ),
        ];
        for xml in malformed {
            let bytes = test_package(&xml, relationship);
            assert!(
                DocxReader
                    .read(&bytes, &FormatOptions::default(), &mut test_context())
                    .is_err()
            );
        }
    }

    #[test]
    fn rejects_paragraphs_under_non_word_body_parents_for_empty_and_nonempty_events() {
        let relationship = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        for paragraph in ["<w:p/>", "<w:p><w:r><w:t>x</w:t></w:r></w:p>"] {
            let xml = format!(
                r#"<w:document xmlns:w="{}" xmlns:x="urn:wrong"><w:body><x:wrapper>{paragraph}</x:wrapper></w:body></w:document>"#,
                std::str::from_utf8(WORD_NS).unwrap()
            );
            let bytes = test_package(&xml, relationship);
            assert!(
                DocxReader
                    .read(&bytes, &FormatOptions::default(), &mut test_context())
                    .is_err(),
                "accepted paragraph under foreign parent: {paragraph}"
            );
        }
    }

    #[test]
    fn rejects_duplicate_document_bodies_for_empty_and_nonempty_events() {
        let relationship = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        let namespace = std::str::from_utf8(WORD_NS).unwrap();
        for second_body in ["<w:body/>", "<w:body></w:body>"] {
            let xml =
                format!(r#"<w:document xmlns:w="{namespace}"><w:body/>{second_body}</w:document>"#);
            let bytes = test_package(&xml, relationship);
            assert!(
                DocxReader
                    .read(&bytes, &FormatOptions::default(), &mut test_context())
                    .is_err(),
                "accepted duplicate body: {second_body}"
            );
        }
    }

    #[test]
    fn rejects_xml_references_outside_word_text() {
        let relationship = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        for reference in ["&amp;", "&unknown;"] {
            let xml = format!(
                r#"<w:document xmlns:w="{}"><w:body>{reference}</w:body></w:document>"#,
                std::str::from_utf8(WORD_NS).unwrap()
            );
            let bytes = test_package(&xml, relationship);
            assert!(
                DocxReader
                    .read(&bytes, &FormatOptions::default(), &mut test_context())
                    .is_err(),
                "accepted reference outside Word text: {reference}"
            );
        }
    }

    #[test]
    fn preserves_cdata_inside_word_text() {
        let relationship = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        let xml = format!(
            r#"<w:document xmlns:w="{}"><w:body><w:p><w:r><w:t>before<![CDATA[inside & literal]]>after</w:t></w:r></w:p></w:body></w:document>"#,
            std::str::from_utf8(WORD_NS).unwrap()
        );
        let bytes = test_package(&xml, relationship);
        let document = DocxReader
            .read(&bytes, &FormatOptions::default(), &mut test_context())
            .unwrap();
        assert!(matches!(
            &document.blocks[0],
            Block::Para(inlines)
                if inlines == &[
                    Inline::Str("beforeinside".into()),
                    Inline::Space,
                    Inline::Str("&".into()),
                    Inline::Space,
                    Inline::Str("literalafter".into()),
                ]
        ));
    }

    #[test]
    fn rejects_predefined_references_in_attributes_before_decoding() {
        let relationship = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        let xml = format!(
            r#"<w:document xmlns:w="{}" data="&amp;"><w:body/></w:document>"#,
            std::str::from_utf8(WORD_NS).unwrap()
        );
        let bytes = test_package(&xml, relationship);
        let error = DocxReader
            .read(&bytes, &FormatOptions::default(), &mut test_context())
            .unwrap_err();
        assert!(
            error
                .message
                .contains("XML references in attributes are not accepted")
        );
    }

    #[test]
    fn decodes_predefined_and_numeric_xml_references_in_text() {
        let relationship = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        let xml = format!(
            r#"<w:document xmlns:w="{}"><w:body><w:p><w:r><w:t>A&amp;B&#x21;&#67;</w:t></w:r></w:p></w:body></w:document>"#,
            std::str::from_utf8(WORD_NS).unwrap()
        );
        let bytes = test_package(&xml, relationship);
        let document = DocxReader
            .read(&bytes, &FormatOptions::default(), &mut test_context())
            .unwrap();
        assert!(
            matches!(&document.blocks[0], Block::Para(inlines) if inlines == &[Inline::Str("A&B!C".into())])
        );
    }

    #[test]
    fn rejects_mismatched_and_truncated_main_document_nesting() {
        let relationship = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        let malformed = [
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>x</w:r></w:t></w:p></w:body></w:document>"#,
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>x</w:t></w:r>"#,
        ];
        for xml in malformed {
            let bytes = test_package(xml, relationship);
            assert!(
                DocxReader
                    .read(&bytes, &FormatOptions::default(), &mut test_context())
                    .is_err()
            );
        }
    }

    #[test]
    fn enforces_main_document_depth_quota_at_boundary() {
        let relationship = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        let xml = format!(
            r#"<w:document xmlns:w="{}"><w:body><w:p><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"#,
            std::str::from_utf8(WORD_NS).unwrap()
        );
        let bytes = test_package(&xml, relationship);
        let quotas = folio_core::resource::ResourceQuotas {
            max_depth: 5,
            ..Default::default()
        };
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas,
            source: Some("depth.docx".into()),
        })
        .unwrap();
        assert!(
            DocxReader
                .read(&bytes, &FormatOptions::default(), &mut context)
                .is_ok()
        );
        context = ConversionContext::new(ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas {
                max_depth: 4,
                ..Default::default()
            },
            source: Some("depth.docx".into()),
        })
        .unwrap();
        let error = DocxReader
            .read(&bytes, &FormatOptions::default(), &mut context)
            .unwrap_err();
        assert!(error.message.contains("depth limit"));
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
    fn reads_revision_text_using_the_selected_policy() {
        let bytes = include_bytes!("../../../tests/compat/docx/reader/revision-policy.docx");
        for (policy, expected) in [
            (TrackChanges::Accept, "before inserted after"),
            (TrackChanges::Reject, "before deleted after"),
        ] {
            let document = DocxReader
                .read(
                    bytes,
                    &FormatOptions {
                        track_changes: Some(policy),
                        ..FormatOptions::default()
                    },
                    &mut test_context(),
                )
                .unwrap();
            let Block::Para(inlines) = &document.blocks[0] else {
                panic!("expected paragraph")
            };
            let text = inlines
                .iter()
                .map(|inline| match inline {
                    Inline::Str(text) => text.as_str(),
                    Inline::Space => " ",
                    _ => panic!("unexpected inline: {inline:?}"),
                })
                .collect::<String>();
            assert_eq!(text, expected);
        }
        let document = DocxReader
            .read(
                bytes,
                &FormatOptions {
                    track_changes: Some(TrackChanges::All),
                    ..FormatOptions::default()
                },
                &mut test_context(),
            )
            .unwrap();
        let Block::Para(inlines) = &document.blocks[0] else {
            panic!("expected paragraph")
        };
        assert!(inlines.iter().any(
            |inline| matches!(inline, Inline::Span(attr, _) if attr.classes == ["insertion"])
        ));
        assert!(
            inlines.iter().any(
                |inline| matches!(inline, Inline::Span(attr, _) if attr.classes == ["deletion"])
            )
        );
    }

    #[test]
    fn rejects_tracked_changes_instead_of_dropping_them() {
        let bytes = include_bytes!("../../../tests/compat/docx/reader/revision-policy.docx");
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: std::env::temp_dir(),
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
