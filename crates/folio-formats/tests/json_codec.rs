use folio_core::model::{Block, Document, Inline, MetaValue};
use folio_formats::json::{decode, encode};

#[test]
fn document_tree_and_version_round_trip() {
    let doc = Document {
        api_version: vec![1, 23, 1, 2],
        metadata: [(
            "title".into(),
            MetaValue::Inlines(vec![Inline::Str("hello".into())]),
        )]
        .into(),
        blocks: vec![Block::Para(vec![
            Inline::Str("one".into()),
            Inline::Space,
            Inline::Strong(vec![Inline::Str("two".into())]),
        ])],
        ..Document::empty()
    };
    let encoded = encode(&doc).unwrap();
    let decoded = decode(&encoded).unwrap();
    assert_eq!(decoded.api_version, doc.api_version);
    assert_eq!(decoded.metadata, doc.metadata);
    assert_eq!(decoded.blocks, doc.blocks);
}

#[test]
fn every_pandoc_12312_constructor_round_trips() {
    let fixture = include_bytes!("fixtures/pandoc-1.23.1.2-all-constructors.json");
    let decoded = decode(fixture).expect("pinned-schema fixture decodes");
    let bytes = encode(&decoded).expect("every modeled constructor encodes");
    let actual = decode(&bytes).expect("encoded fixture decodes");
    assert_eq!(actual, decoded);
    let expected_json: serde_json::Value = serde_json::from_slice(fixture).unwrap();
    let actual_json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        actual_json, expected_json,
        "wire representation should match the Pandoc fixture semantically"
    );
}

#[test]
fn malformed_and_unsupported_trees_have_pointer_context() {
    let wrong_version = br#"{"pandoc-api-version":[2,0],"meta":{},"blocks":[]}"#;
    assert!(decode(wrong_version).unwrap_err().pointer == "/pandoc-api-version");
    let unknown = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"NoSuchBlock"}]}"#;
    let error = decode(unknown).unwrap_err();
    assert_eq!(error.pointer, "/blocks/0");
    assert!(error.message.contains("unknown") || error.message.contains("unsupported"));

    let wrong_arity =
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Header","c":[1,[]]}]}"#;
    let error = decode(wrong_arity).unwrap_err();
    assert_eq!(error.pointer, "/blocks/0/c");
    assert!(error.message.contains("expected 3"));

    let payload_on_nullary = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Space","c":[]}]}]}"#;
    let error = decode(payload_on_nullary).unwrap_err();
    assert_eq!(error.pointer, "/blocks/0/c/0");
    assert!(error.message.contains("nullary"));
}
