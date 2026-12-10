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
