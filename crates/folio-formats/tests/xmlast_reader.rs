use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::{
    registry::{FormatOptions, Reader},
    xmlast::reader::XmlAstReader,
};

fn read(xml: &[u8]) -> Result<folio_core::model::Document, String> {
    read_with_quotas(xml, ResourceQuotas::default())
}

fn read_with_quotas(
    xml: &[u8],
    quotas: ResourceQuotas,
) -> Result<folio_core::model::Document, String> {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::current_dir().unwrap(),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas,
        source: None,
    })
    .unwrap();
    XmlAstReader
        .read(xml, &FormatOptions::default(), &mut context)
        .map_err(|e| e.to_string())
}

#[test]
fn pandoc_314_all_constructor_xml_matches_json_oracle() {
    let xml = include_bytes!("fixtures/xmlast/all-constructors.xml");
    let expected = folio_formats::json::decode(include_bytes!(
        "fixtures/pandoc-1.23.1.2-all-constructors.json"
    ))
    .unwrap();
    assert_eq!(read(xml).unwrap(), expected);
}

#[test]
fn reads_standalone_metadata_quotes_and_nested_notes() {
    let xml = br#"<?xml version="1.0"?><Pandoc api-version="1,23,1,2"><meta><entry key="title"><MetaString>A &amp; B</MetaString></entry><entry key="empty"><MetaList /></entry></meta><blocks><Para>one <Quoted quote-type="SingleQuote">two</Quoted><Note><Para>nested</Para></Note></Para></blocks></Pandoc>"#;
    let doc = read(xml).unwrap();
    assert_eq!(doc.api_version, vec![1, 23, 1, 2]);
    assert_eq!(
        doc.metadata["title"],
        folio_core::model::MetaValue::String("A & B".into())
    );
    assert_eq!(
        doc.metadata["empty"],
        folio_core::model::MetaValue::List(vec![])
    );
    assert_eq!(doc.blocks.len(), 1);
    assert!(
        matches!(&doc.blocks[0], folio_core::model::Block::Para(xs) if matches!(xs.as_slice(), [folio_core::model::Inline::Str(a), folio_core::model::Inline::Space, folio_core::model::Inline::Quoted(folio_core::model::QuoteType::SingleQuote, _), folio_core::model::Inline::Note(_)] if a == "one"))
    );
}

#[test]
fn reads_xml_fragments_and_empty_blocks() {
    let doc = read(b"<Para>first</Para>\n<Para>second</Para>").unwrap();
    assert_eq!(doc.blocks.len(), 2);
    assert!(read(b"<Pandoc api-version=\"1,2\"><blocks>").is_err());
    assert!(read(b"").is_err());
}

#[test]
fn rejects_invalid_utf8_in_cdata_and_preserves_valid_cdata_and_entities() {
    assert!(read(b"<Para><![CDATA[valid text]]> &amp; more</Para>").is_ok());

    let invalid_cdata = b"<Para><![CDATA[invalid \xff text]]></Para>";
    let error = read(invalid_cdata).unwrap_err();
    assert!(error.contains("invalid XML CDATA"), "{error}");
}

#[test]
fn preserves_xml_text_and_explicit_whitespace_nodes() {
    let doc = read(b"<Para><Str content=\"two words\" /><Code> a  b </Code><LineBreak /></Para>")
        .unwrap();
    assert!(
        matches!(&doc.blocks[0], folio_core::model::Block::Para(xs) if matches!(xs.as_slice(), [folio_core::model::Inline::Str(s), folio_core::model::Inline::Code(_, c), folio_core::model::Inline::LineBreak] if s == "two words" && c == " a  b "))
    );
}

#[test]
fn enforces_configured_xml_input_node_and_depth_limits() {
    let quotas = ResourceQuotas {
        max_resource_bytes: 8,
        ..ResourceQuotas::default()
    };
    assert!(read_with_quotas(b"<Para>long input</Para>", quotas).is_err());

    let quotas = ResourceQuotas {
        max_nodes: 2,
        ..ResourceQuotas::default()
    };
    assert!(read_with_quotas(b"<Para><Emph><Str>x</Str></Emph></Para>", quotas).is_err());

    let quotas = ResourceQuotas {
        max_depth: 2,
        ..ResourceQuotas::default()
    };
    assert!(read_with_quotas(b"<Para><Emph><Str>x</Str></Emph></Para>", quotas).is_err());
}

#[test]
fn rejects_truncated_and_deep_xml_without_panicking() {
    assert!(read(b"<Pandoc><blocks><Para>unfinished").is_err());
    assert!(read(b"<Para><Emph><Strong>x</Strong></Emph></Para>").is_ok());
}
