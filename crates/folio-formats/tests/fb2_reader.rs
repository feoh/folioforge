use folio_formats::registry::{Direction, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;
use std::path::{Path, PathBuf};

const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/fb2/reader");

fn read(source: &[u8], options: &FormatOptions) -> Result<folio_core::model::Document, String> {
    let registry = FormatRegistry::builtins();
    registry
        .validate_options(Direction::Input, "fb2", options)
        .map_err(|error| error.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from(FIXTURE_DIR),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .map_err(|error| error.to_string())?;
    registry
        .reader("fb2")
        .map_err(|error| error.to_string())?
        .read(source, options, &mut context)
        .map_err(|error| error.to_string())
}

fn snapshot(name: &str) -> Value {
    serde_json::from_slice(
        &std::fs::read(Path::new(FIXTURE_DIR).join(format!("tab-options.{name}.expected.json")))
            .unwrap(),
    )
    .unwrap()
}

#[test]
fn fb2_tab_options_match_pandoc_314_and_bound_normalization() {
    let source = std::fs::read(Path::new(FIXTURE_DIR).join("tab-options.fb2")).unwrap();
    let options_and_snapshots = [
        (FormatOptions::default(), "default"),
        (
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
            "stop-2",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
            "stop-8",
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
    ];
    for (options, name) in options_and_snapshots {
        let document = read(&source, &options).unwrap();
        let actual: Value =
            serde_json::from_slice(&folio_formats::json::encode(&document).unwrap()).unwrap();
        assert_eq!(actual, snapshot(name), "{name}");
    }

    let source = format!(
        "\u{feff}{}",
        String::from_utf8(source).unwrap().replace('\n', "\r\n")
    );
    let document = read(source.as_bytes(), &FormatOptions::default()).unwrap();
    let actual: Value =
        serde_json::from_slice(&folio_formats::json::encode(&document).unwrap()).unwrap();
    assert_eq!(actual, snapshot("default"));

    let error = read(
        &source.as_bytes()[3..],
        &FormatOptions {
            tab_stop: Some(0),
            ..FormatOptions::default()
        },
    )
    .unwrap_err();
    assert!(error.contains("tab stop must be greater than zero"));
}
