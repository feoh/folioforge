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

#[test]
fn layout_and_member_order_do_not_change_the_document() {
    let document = r#" { "meta" : {} , "unknown" : [ {"a":1} ] ,
        "blocks" : [
            {"t":"Div","c":[["",["a"],[]],[
                {"t" : "BulletList" , "c" : [ [ {"t":"Plain","c":[{"t":"Str","c":"x\n\u00e9"}]} ] , [ ] ] },
                {"t":"OrderedList","c":[[3,{"t":"Decimal"},{"t":"Period"}],[[{"t":"Para","c":[]}]]]}
            ]]},
            {"t":"BlockQuote","c":[{"t":"HorizontalRule"}]}
        ],
        "pandoc-api-version" : [1,23,1,2] } "#;
    let expected = decode(document.as_bytes()).unwrap();
    assert_eq!(expected.blocks.len(), 2);
    // Values are maps in alphabetical order, so the content comes first.
    let reordered: serde_json::Value = serde_json::from_str(document).unwrap();
    let reordered = serde_json::to_string_pretty(&reordered).unwrap();
    assert!(reordered.find("\"c\"") < reordered.find("\"t\""));
    assert_eq!(decode(reordered.as_bytes()).unwrap(), expected);
    assert_eq!(decode(&encode(&expected).unwrap()).unwrap(), expected);
}

#[test]
fn errors_inside_containers_and_after_them_are_reported() {
    let document = |blocks: &str| {
        format!(r#"{{"pandoc-api-version":[1,23,1,2],"meta":{{}},"blocks":[{blocks}]}}"#)
    };
    let nested = document(r#"{"t":"Div","c":[["",[],[]],[{"t":"Nope"}]]}"#);
    assert_eq!(
        decode(nested.as_bytes()).unwrap_err().pointer,
        "/blocks/0/c/1/0"
    );
    for malformed in [
        document(r#"{"t":"Para","c":[}"#),
        document(r#"{"t":"Para","c":[]},"#),
        format!("{} x", document("")),
        document(r#"{"t":"Para","c":[]"#),
        r#"{"pandoc-api-version":[1,23],"meta":{}"#.to_owned(),
    ] {
        let error = decode(malformed.as_bytes()).unwrap_err();
        assert!(error.message.contains("invalid JSON"), "{error}");
    }
}
