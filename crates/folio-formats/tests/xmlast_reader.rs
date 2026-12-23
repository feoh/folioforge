use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::{
    registry::{FormatOptions, Reader},
    xmlast::reader::XmlAstReader,
};
use sha2::{Digest, Sha256};

fn read(xml: &[u8]) -> Result<folio_core::model::Document, String> {
    read_with_quotas(xml, ResourceQuotas::default())
}

fn read_with_options(
    xml: &[u8],
    options: &FormatOptions,
) -> Result<folio_core::model::Document, String> {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::current_dir().unwrap(),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    XmlAstReader
        .read(xml, options, &mut context)
        .map_err(|e| e.to_string())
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

fn read_in_context(
    xml: &[u8],
    base: &std::path::Path,
    roots: Vec<std::path::PathBuf>,
) -> (folio_core::model::Document, ConversionContext) {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: base.to_owned(),
        allowed_roots: roots,
        search_paths: vec![],
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let document = XmlAstReader
        .read(xml, &FormatOptions::default(), &mut context)
        .unwrap();
    (document, context)
}

#[test]
fn xml_tab_options_match_pandoc_314_and_normalize_bom_crlf() {
    let source = include_bytes!("compat/xmlast/reader/tab-options.xml");
    let snapshot_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/compat/xmlast/reader");
    for (options, name) in [
        (FormatOptions::default(), "default"),
        (
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
            "default",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
            "preserve-false-stop-8",
        ),
        (
            FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            "preserve",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                preserve_tabs: false,
                ..FormatOptions::default()
            },
            "preserve-false-stop-8",
        ),
    ] {
        let document = read_with_options(source, &options).unwrap();
        let actual: serde_json::Value =
            serde_json::from_slice(&folio_formats::json::encode(&document).unwrap()).unwrap();
        let expected: serde_json::Value = serde_json::from_slice(
            &std::fs::read(snapshot_dir.join(format!("tab-options.{name}.expected.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(actual, expected, "{name}");
    }
    let source = format!(
        "\u{feff}{}",
        String::from_utf8(source.to_vec())
            .unwrap()
            .replace('\n', "\r\n")
    );
    let document = read_with_options(source.as_bytes(), &FormatOptions::default()).unwrap();
    let actual: serde_json::Value =
        serde_json::from_slice(&folio_formats::json::encode(&document).unwrap()).unwrap();
    let expected: serde_json::Value = serde_json::from_slice(
        &std::fs::read(snapshot_dir.join("tab-options.default.expected.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(actual, expected);
    assert!(
        read_with_options(
            source.as_bytes(),
            &FormatOptions {
                tab_stop: Some(0),
                ..FormatOptions::default()
            }
        )
        .unwrap_err()
        .contains("tab stop must be greater than zero")
    );
}

#[test]
fn pandoc_314_ordinary_xml_matches_pinned_json_oracle() {
    let xml = include_bytes!("compat/xmlast/reader/ordinary.xml");
    let expected = folio_formats::json::decode(include_bytes!(
        "compat/xmlast/reader/ordinary.expected.json"
    ))
    .unwrap();
    assert_eq!(read(xml).unwrap(), expected);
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
fn resolves_allowed_local_and_data_images_without_changing_pandoc_targets() {
    let fixture_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/xmlast");
    let (doc, context) = read_in_context(
        include_bytes!("fixtures/xmlast/images.xml"),
        &fixture_dir,
        vec![fixture_dir.clone()],
    );
    let local: [u8; 32] = Sha256::digest(b"local-image-bytes\n").into();
    let embedded: [u8; 32] = Sha256::digest(b"inline-image").into();
    assert_eq!(context.resource_count(), 2);
    assert_eq!(doc.media_references.len(), 2);
    assert!(
        doc.media
            .get(&folio_core::model::ContentDigest(local))
            .is_some()
    );
    assert!(
        doc.media
            .get(&folio_core::model::ContentDigest(embedded))
            .is_some()
    );
    let folio_core::model::Block::Para(inlines) = &doc.blocks[0] else {
        panic!("expected paragraph")
    };
    let targets: Vec<&str> = inlines
        .iter()
        .filter_map(|inline| match inline {
            folio_core::model::Inline::Image(_, _, target) => Some(target.url.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        targets,
        ["local.png", "data:image/png;base64,aW5saW5lLWltYWdl",]
    );
}

#[test]
fn missing_or_denied_images_warn_but_malformed_and_quota_limited_data_fail() {
    let fixture_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/xmlast");
    let xml = b"<Para><Image src=\"missing.png\" /><Image src=\"local.png\" /><Image src=\"https://example.test/image.png\" /></Para>";
    let (doc, mut context) = read_in_context(xml, &fixture_dir, vec![]);
    assert!(doc.media_references.is_empty());
    let warnings = context.take_warnings();
    assert_eq!(warnings.len(), 2);
    assert!(
        warnings
            .iter()
            .any(|warning| warning.code == folio_core::model::DiagnosticCode::ResourceNotFound)
    );
    assert!(
        warnings
            .iter()
            .any(|warning| warning.code == folio_core::model::DiagnosticCode::ResourceDenied)
    );

    assert!(read(b"<Para><Image src=\"data:image/png;base64,%%%\" /></Para>").is_err());
    let quota = ResourceQuotas {
        max_resource_bytes: 8,
        ..ResourceQuotas::default()
    };
    let oversized =
        b"<Para><Image src=\"data:image/png;base64,bG9uZy1pbWFnZS1ieXRlcw==\" /></Para>";
    assert!(read_with_quotas(oversized, quota).is_err());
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
    assert!(read(b"").unwrap().blocks.is_empty());
}

#[test]
fn rejects_invalid_utf8_in_cdata_and_preserves_valid_cdata_and_entities() {
    assert!(read(b"<Para><![CDATA[valid text]]> &amp; more</Para>").is_ok());

    let invalid_cdata = b"<Para><![CDATA[invalid \xff text]]></Para>";
    let error = read(invalid_cdata).unwrap_err();
    assert!(error.contains("invalid utf-8"), "{error}");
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

#[test]
fn text_and_unknown_elements_outside_of_inlines_are_errors() {
    for source in [
        "<BlockQuote>bare</BlockQuote>",
        "<Para><Para>nested</Para></Para>",
        "<Unknown />",
        "<Para><Unknown /></Para>",
    ] {
        assert!(read(source.as_bytes()).is_err(), "{source}");
    }
}

#[test]
fn space_counts_are_bounded() {
    let quotas = ResourceQuotas {
        max_nodes: 50,
        ..ResourceQuotas::default()
    };
    let source = b"<Para><Space count=\"9000000000000000000\" /></Para>";
    assert!(read_with_quotas(source, quotas).is_err());
}

#[test]
fn table_captions_keep_short_and_long_parts() {
    let doc = read(
        b"<Table><Caption><ShortCaption>brief</ShortCaption><Para>long</Para></Caption><colspecs><ColSpec col-width=\"0.5\" /></colspecs></Table>",
    )
    .unwrap();
    let folio_core::model::Block::Table(table) = &doc.blocks[0] else {
        panic!("expected table")
    };
    assert_eq!(
        table.caption.short,
        Some(vec![folio_core::model::Inline::Str("brief".into())])
    );
    assert_eq!(table.caption.long.len(), 1);
    assert_eq!(table.columns[0].width, Some(0.5));
}
