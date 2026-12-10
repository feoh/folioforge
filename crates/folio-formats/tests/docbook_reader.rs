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
        .read(source, &FormatOptions::default(), &mut context)
        .map_err(|e| e.to_string())?;
    serde_json::from_slice(&folio_formats::json::encode(&doc).unwrap()).map_err(|e| e.to_string())
}
fn expected(name: &str) -> Value {
    serde_json::from_slice(&fixture(name)).unwrap()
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
