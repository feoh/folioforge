use folio_formats::registry::{FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;
use std::path::Path;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/docbook");
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURES).join(name)).unwrap()
}
fn read(name: &str, format: &str) -> Result<Value, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader(format).map_err(|e| e.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .map_err(|e| e.to_string())?;
    let doc = reader
        .read(&fixture(name), &FormatOptions::default(), &mut context)
        .map_err(|e| e.to_string())?;
    serde_json::from_slice(&folio_formats::json::encode(&doc).unwrap()).map_err(|e| e.to_string())
}
fn read_xml(source: &[u8]) -> Result<Value, String> {
    read_xml_with(source, &FormatOptions::default())
}
fn read_xml_with(source: &[u8], options: &FormatOptions) -> Result<Value, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("docbook").map_err(|e| e.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .map_err(|e| e.to_string())?;
    let doc = reader
        .read(source, options, &mut context)
        .map_err(|e| e.to_string())?;
    serde_json::from_slice(&folio_formats::json::encode(&doc).unwrap()).map_err(|e| e.to_string())
}
fn expected(name: &str) -> Value {
    serde_json::from_slice(&fixture(name)).unwrap()
}
#[test]
fn docbook_tab_options_match_pandoc_314() {
    let fixture_dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/compat/docbook/reader");
    let source = std::fs::read(fixture_dir.join("tab-options.xml")).unwrap();
    for (options, expected_name) in [
        (FormatOptions::default(), "tab-options.default"),
        (
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
            "tab-options.stop-2",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
            "tab-options.stop-8",
        ),
        (
            FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            "tab-options.preserve",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                preserve_tabs: false,
                ..FormatOptions::default()
            },
            "tab-options.preserve-false-stop-8",
        ),
    ] {
        let actual = read_xml_with(&source, &options).unwrap();
        let expected: Value = serde_json::from_slice(
            &std::fs::read(fixture_dir.join(format!("{expected_name}.expected.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(actual, expected, "{expected_name}");
    }
    let source = String::from_utf8(source).unwrap();
    let source = format!("\u{feff}{}", source.replace('\n', "\r\n"));
    assert_eq!(
        read_xml_with(source.as_bytes(), &FormatOptions::default()).unwrap(),
        read_xml_with(
            &std::fs::read(fixture_dir.join("tab-options.xml")).unwrap(),
            &FormatOptions::default()
        )
        .unwrap()
    );
    assert!(
        read_xml_with(
            b"<article><programlisting>\ta</programlisting></article>",
            &FormatOptions {
                tab_stop: Some(usize::MAX),
                ..FormatOptions::default()
            }
        )
        .unwrap_err()
        .contains("normalized input exceeds")
    );
}

#[test]
fn docbook_cals_entry_alignment_matches_pandoc_314() {
    let fixture_dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/compat/docbook/reader");
    let source = std::fs::read(fixture_dir.join("entry-alignment.xml")).unwrap();
    let actual = read_xml(&source).unwrap();
    let expected: Value = serde_json::from_slice(
        &std::fs::read(fixture_dir.join("entry-alignment.expected.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn docbook_inline_mediaobject_matches_pandoc_314() {
    let fixture_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/compat/docbook/reader");
    let source = std::fs::read(fixture_dir.join("inline-media.xml")).unwrap();
    let actual = read_xml(&source).unwrap();
    let expected: Value = serde_json::from_slice(
        &std::fs::read(fixture_dir.join("inline-media.expected.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn docbook_v4_v5_oracle_cases_match() {
    assert_eq!(
        read("unnamespaced-v4.xml", "docbook").unwrap(),
        expected("unnamespaced-v4.pandoc-3.14.json")
    );
    assert_eq!(
        read("namespaced-v5.xml", "docbook").unwrap(),
        expected("namespaced-v5.pandoc-3.14.json")
    );
}
#[test]
fn docbook_resolves_allowed_and_embedded_media_without_changing_targets() {
    use folio_core::model::ContentDigest;

    let registry = FormatRegistry::builtins();
    let reader = registry.reader("docbook").unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: Path::new(FIXTURES).to_path_buf(),
        allowed_roots: vec![Path::new(FIXTURES).to_path_buf()],
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let doc = reader
        .read(
            &fixture("media-resources.xml"),
            &FormatOptions::default(),
            &mut context,
        )
        .unwrap();
    let json: Value = serde_json::from_slice(&folio_formats::json::encode(&doc).unwrap()).unwrap();
    let expected_314: Value = serde_json::from_slice(include_bytes!(
        "../../../tests/compat/docbook/reader/media-resources-3.14.json"
    ))
    .unwrap();
    assert_eq!(json, expected_314);

    let urls: Vec<_> = json["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|block| block["c"][0]["c"][2][0].as_str().unwrap())
        .collect();
    assert_eq!(
        urls,
        [
            "media.svg",
            "data:image/png;base64,AQIDBA==",
            "https://example.invalid/remote.png",
            "missing.png",
        ]
    );
    let local_bytes = fixture("media.svg");
    let local_digest = ContentDigest([
        0xbd, 0xfa, 0x92, 0x4e, 0xd5, 0x8e, 0x2b, 0x79, 0xb2, 0x7b, 0xb3, 0xbe, 0xe0, 0x25, 0x68,
        0x34, 0x0a, 0xe5, 0x88, 0xa5, 0xe5, 0x27, 0xa8, 0xfb, 0x44, 0x25, 0x1a, 0xd8, 0x2a, 0x18,
        0xfd, 0x6e,
    ]);
    let embedded_digest = ContentDigest([
        0x9f, 0x64, 0xa7, 0x47, 0xe1, 0xb9, 0x7f, 0x13, 0x1f, 0xab, 0xb6, 0xb4, 0x47, 0x29, 0x6c,
        0x9b, 0x6f, 0x02, 0x01, 0xe7, 0x9f, 0xb3, 0xc5, 0x35, 0x6e, 0x6c, 0x77, 0xe8, 0x9b, 0x6a,
        0x80, 0x6a,
    ]);
    assert_eq!(doc.media.len(), 2);
    assert_eq!(
        doc.media_references[0].digest, local_digest,
        "{:?}",
        doc.media_references
    );
    assert_eq!(doc.media.total_bytes(), local_bytes.len() + 4);
    assert_eq!(
        doc.media.get(&local_digest).unwrap().bytes.as_ref(),
        local_bytes
    );
    assert_eq!(
        doc.media.get(&embedded_digest).unwrap().bytes.as_ref(),
        &[1, 2, 3, 4]
    );
    assert_eq!(context.resource_count(), 2);
    assert_eq!(context.total_bytes(), (local_bytes.len() + 4) as u64);
}

#[test]
fn docbook_bounds_declared_table_column_count() {
    const MAX_COLUMNS: usize = 4096;
    for (cols, expected) in [
        ("0", 0),
        ("1", 1),
        ("4096", MAX_COLUMNS),
        ("4097", 0),
        ("18446744073709551615", 0),
        ("18446744073709551616", 0),
        ("999999999999999999999999999999999999", 0),
        ("not-a-number", 0),
    ] {
        let xml = format!(
            "<article><informaltable><tgroup cols=\"{cols}\"><tbody><row><entry>x</entry></row></tbody></tgroup></informaltable></article>"
        );
        let document = read_xml(xml.as_bytes()).unwrap();
        let columns = document["blocks"][0]["c"][2].as_array().unwrap();
        assert_eq!(columns.len(), expected, "cols={cols}");
        assert!(columns.len() <= MAX_COLUMNS, "cols={cols}");
    }
}

#[test]
fn docbook_bounds_column_specs_across_the_document() {
    const TABLE_COLUMNS: usize = 4096;
    const DOCUMENT_COLUMNS: usize = 65_536;

    let document_with_tables = |count: usize| {
        let table = format!(
            "<informaltable><tgroup cols=\"{TABLE_COLUMNS}\"><tbody><row><entry>x</entry></row></tbody></tgroup></informaltable>"
        );
        format!("<article>{}</article>", table.repeat(count))
    };
    let exact_boundary =
        read_xml(document_with_tables(DOCUMENT_COLUMNS / TABLE_COLUMNS).as_bytes()).unwrap();
    let exact_tables = exact_boundary["blocks"].as_array().unwrap();
    assert_eq!(exact_tables.len(), DOCUMENT_COLUMNS / TABLE_COLUMNS);
    assert_eq!(
        exact_tables
            .iter()
            .map(|block| block["c"][2].as_array().unwrap().len())
            .sum::<usize>(),
        DOCUMENT_COLUMNS
    );

    let over_boundary =
        read_xml(document_with_tables(DOCUMENT_COLUMNS / TABLE_COLUMNS + 1).as_bytes()).unwrap();
    let over_tables = over_boundary["blocks"].as_array().unwrap();
    assert_eq!(over_tables.len(), DOCUMENT_COLUMNS / TABLE_COLUMNS);
    assert_eq!(
        over_tables
            .iter()
            .map(|block| block["c"][2].as_array().unwrap().len())
            .sum::<usize>(),
        DOCUMENT_COLUMNS
    );
}

#[test]
fn docbook_rejects_invalid_cals_column_ranges() {
    for range in [
        r#"namest="c0" nameend="c1""#,
        r#"namest="c-1" nameend="c1""#,
        r#"namest="c2" nameend="c1""#,
        r#"namest="c9223372036854775808" nameend="c9223372036854775809""#,
        r#"namest="c1""#,
        r#"nameend="c2""#,
    ] {
        let xml = format!(
            "<article><informaltable><tgroup cols=\"2\"><tbody><row><entry {range}>x</entry></row></tbody></tgroup></informaltable></article>"
        );
        assert!(read_xml(xml.as_bytes()).is_err(), "accepted {range}");
    }
}
#[test]
fn docbook_bounds_large_shallow_xml_node_count() {
    let mut xml = String::from("<article>");
    for _ in 0..1_000_001 {
        xml.push_str("<para/>");
    }
    xml.push_str("</article>");
    assert!(xml.len() < 32 * 1024 * 1024);
    let error = read_xml(xml.as_bytes()).unwrap_err();
    assert!(error.contains("node count exceeds"), "{error}");
}
#[test]
fn docbook_alias_and_empty_minimal_malformed_inputs() {
    let registry = FormatRegistry::builtins();
    assert!(registry.reader("docbook4").is_err());
    assert!(registry.reader("docbook5").is_err());
    assert!(
        registry
            .reader("docbook")
            .unwrap()
            .supports_extension("xml")
    );
    assert!(
        registry
            .reader("docbook")
            .unwrap()
            .supports_extension("dbk")
    );
    assert_eq!(
        read("unnamespaced-v4.xml", "docbook").unwrap(),
        read("unnamespaced-v4.xml", "docbook").unwrap()
    );
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("docbook").unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let empty = reader
        .read(b"<book/>", &FormatOptions::default(), &mut context)
        .unwrap();
    assert!(empty.blocks.is_empty());
    let minimal=reader.read(b"<book><title>Minimal</title><chapter><title>One</title><para>x</para></chapter></book>",&FormatOptions::default(),&mut context).unwrap();
    assert_eq!(minimal.blocks.len(), 2);
    assert!(
        reader
            .read(b"<book><chapter>", &FormatOptions::default(), &mut context)
            .is_err()
    );
    assert!(
        reader
            .read(
                b"<book><chapter></wrong></book>",
                &FormatOptions::default(),
                &mut context
            )
            .is_err()
    );
}
