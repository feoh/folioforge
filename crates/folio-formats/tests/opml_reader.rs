use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::{
    json,
    registry::{FormatOptions, FormatRegistry},
};
use serde_json::Value;
use std::path::PathBuf;

#[test]
fn opml_reader_matches_independent_pandoc_314_probe() {
    let source = include_bytes!("compat/opml/reader/opml-probe.opml");
    let expected: Value =
        serde_json::from_str(include_str!("compat/opml/reader/opml-probe.expected.json")).unwrap();
    let registry = FormatRegistry::builtins();
    let document = registry
        .reader("opml")
        .unwrap()
        .read(
            source,
            &FormatOptions::default(),
            &mut ConversionContext::new(ResourceOptions {
                input_base: PathBuf::from("."),
                allowed_roots: Vec::new(),
                search_paths: Vec::new(),
                quotas: ResourceQuotas::default(),
                source: None,
            })
            .unwrap(),
        )
        .unwrap();
    let actual: Value = serde_json::from_slice(&json::encode(&document).unwrap()).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn opml_reader_rejects_malformed_nesting_without_panicking() {
    assert!(folio_formats::opml::read("<opml><body></opml>").is_err());
    let deeply_nested = format!("{}{}{}", "<a>".repeat(513), "", "</a>".repeat(513));
    assert!(folio_formats::opml::read(&deeply_nested).is_err());
}
