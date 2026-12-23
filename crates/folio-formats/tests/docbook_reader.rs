use folio_formats::extensions::accepts;
use folio_formats::registry::Direction;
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
fn docbook_table_columns_come_from_cells_not_the_declared_count() {
    for cols in ["0", "1", "4096", "18446744073709551616", "not-a-number"] {
        let xml = format!(
            "<article><informaltable><tgroup cols=\"{cols}\"><tbody><row><entry>x</entry></row></tbody></tgroup></informaltable></article>"
        );
        let document = read_xml(xml.as_bytes()).unwrap();
        let columns = document["blocks"][0]["c"][2].as_array().unwrap();
        assert_eq!(columns.len(), 1, "cols={cols}");
    }
}

#[test]
fn docbook_bounds_the_filled_table_grid() {
    let xml = format!(
        "<article><informaltable><tgroup>{}<tbody>{}</tbody></tgroup></informaltable></article>",
        "<colspec colwidth=\"1*\"/>".repeat(3_000),
        "<row/>".repeat(3_000)
    );
    let error = read_xml(xml.as_bytes()).unwrap_err();
    assert!(error.contains("table grid exceeds"), "{error}");
}

#[test]
fn docbook_ignores_unknown_cals_column_ranges() {
    for range in [
        r#"namest="c0" nameend="c1""#,
        r#"namest="c2" nameend="c1""#,
        r#"namest="c1""#,
        r#"nameend="c2""#,
    ] {
        let xml = format!(
            "<article><informaltable><tgroup cols=\"2\"><tbody><row><entry {range}>x</entry></row></tbody></tgroup></informaltable></article>"
        );
        let document = read_xml(xml.as_bytes()).unwrap();
        assert_eq!(
            document["blocks"][0]["c"][4][0][3][0][1][0][3], 1,
            "{range}"
        );
    }
}

#[test]
fn docbook_bounds_the_nodes_of_a_small_document_that_expands() {
    let xml = format!(
        "<!DOCTYPE article [<!ENTITY a \"{}\"><!ENTITY b \"{}\">]><article>{}</article>",
        "<para/>".repeat(1000),
        "&a;".repeat(100),
        "&b;".repeat(11),
    );
    let error = read_xml(xml.as_bytes()).unwrap_err();
    assert!(error.contains("more than 1000000 nodes"), "{error}");
}

#[test]
fn docbook_accepts_more_nodes_in_a_document_that_writes_them_out() {
    let xml = format!("<article>{}</article>", "<para/>".repeat(1_000_001));
    assert!(read_xml(xml.as_bytes()).is_ok());
}
#[test]
fn docbook_alias_and_empty_minimal_malformed_inputs() {
    let registry = FormatRegistry::builtins();
    assert!(registry.reader("docbook4").is_err());
    assert!(registry.reader("docbook5").is_err());
    // File name extensions are not extensions of the format.
    for (name, accepted) in [
        ("east_asian_line_breaks", true),
        ("xml", false),
        ("dbk", false),
    ] {
        assert_eq!(accepts(Direction::Input, "docbook", name), accepted);
    }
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

#[test]
fn docbook_bounds_text_that_references_repeat() {
    let label = "x".repeat(1_000_000);
    let xml = format!(
        "<article><section id=\"s\" xreflabel=\"{label}\"/><para>{}</para></article>",
        "<xref linkend=\"s\"/>".repeat(100)
    );
    let error = read_xml(xml.as_bytes()).unwrap_err();
    assert!(error.contains("reference label exceeds"), "{error}");
}

#[test]
fn docbook_shifts_every_heading_below_a_part() {
    let document = read_xml(
        b"<book><part><title>P</title><chapter><title>C</title><para>x<footnote><section><title>N</title></section></footnote></para></chapter></part></book>",
    )
    .unwrap();
    assert_eq!(document["blocks"][0]["c"][0], 1);
    assert_eq!(document["blocks"][1]["c"][0], 2);
    assert_eq!(document["blocks"][2]["c"][1]["c"][0]["c"][0], 3);
}
