use super::writer::encode;
use crate::{office_package::OfficePackage, package::PackageLimits};
use folio_core::model::{Block, Document, Inline};
use std::io::Cursor;

#[test]
fn emits_a_valid_word_package_with_typed_text_and_styles() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![
        Inline::Str("Writer".into()),
        Inline::Space,
        Inline::Strong(vec![Inline::Str("fixture".into())]),
    ]));
    let bytes = encode(&document, None).unwrap();
    let mut package = OfficePackage::open(Cursor::new(bytes), PackageLimits::default()).unwrap();
    assert_eq!(package.office_document().unwrap(), "word/document.xml");
    for part in [
        "word/webSettings.xml",
        "word/settings.xml",
        "word/theme/theme1.xml",
        "word/fontTable.xml",
        "word/comments.xml",
        "word/footnotes.xml",
        "word/_rels/footnotes.xml.rels",
        "docProps/app.xml",
        "docProps/core.xml",
        "docProps/custom.xml",
    ] {
        assert!(
            package.read_part(part).is_ok(),
            "missing package part {part}"
        );
    }
    let app_properties = String::from_utf8(package.read_part("docProps/app.xml").unwrap()).unwrap();
    assert!(app_properties.contains("<Application>Microsoft Word 12.0.0</Application>"));
    let content_types =
        String::from_utf8(package.read_part("[Content_Types].xml").unwrap()).unwrap();
    assert!(content_types.contains("<Default Extension=\"xml\" ContentType=\"application/xml\"/>"));
    assert!(content_types.contains("<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>"));
    assert!(content_types.contains("<Default Extension=\"odttf\" ContentType=\"application/vnd.openxmlformats-officedocument.obfuscatedFont\"/>"));
    assert!(content_types.contains("PartName=\"/word/webSettings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.webSettings+xml\""));
    let xml = package.read_part("word/document.xml").unwrap();
    let xml = String::from_utf8(xml).unwrap();
    assert!(xml.contains("Writer"));
    assert!(xml.contains("<w:b/>"));
}

#[test]
fn passes_through_app_properties_from_an_authored_reference_docx() {
    let document = Document::empty();
    let reference = include_bytes!("../../tests/compat/docx/writer/reference.docx");
    let bytes = encode(&document, Some(reference)).unwrap();
    let mut package = OfficePackage::open(Cursor::new(bytes), PackageLimits::default()).unwrap();
    let app_properties = package.read_part("docProps/app.xml").unwrap();
    assert_eq!(
        String::from_utf8(app_properties).unwrap(),
        String::from_utf8(
            OfficePackage::open(Cursor::new(reference), PackageLimits::default())
                .unwrap()
                .read_part("docProps/app.xml")
                .unwrap()
        )
        .unwrap()
    );
}

#[test]
fn reports_unimplemented_ast_shapes_instead_of_dropping_them() {
    let mut document = Document::empty();
    document
        .blocks
        .push(Block::LineBlock(vec![vec![Inline::Str("line".into())]]));
    let error = encode(&document, None).unwrap_err().to_string();
    assert!(error.contains("unsupported DOCX AST shape: block constructor"));
}
