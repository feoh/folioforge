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
    let bytes = encode(&document).unwrap();
    let mut package = OfficePackage::open(Cursor::new(bytes), PackageLimits::default()).unwrap();
    assert_eq!(package.office_document().unwrap(), "word/document.xml");
    let xml = package.read_part("word/document.xml").unwrap();
    let xml = String::from_utf8(xml).unwrap();
    assert!(xml.contains("Writer"));
    assert!(xml.contains("<w:b/>"));
}

#[test]
fn reports_unimplemented_ast_shapes_instead_of_dropping_them() {
    let mut document = Document::empty();
    document
        .blocks
        .push(Block::LineBlock(vec![vec![Inline::Str("line".into())]]));
    let error = encode(&document).unwrap_err().to_string();
    assert!(error.contains("unsupported DOCX AST shape: block constructor"));
}
