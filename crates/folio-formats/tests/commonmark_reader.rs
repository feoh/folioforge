use folio_formats::registry::{FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;

fn read(name: &str, source: &str) -> Result<Value, String> {
    read_with_options(name, source, FormatOptions::default())
}

fn read_with_options(name: &str, source: &str, options: FormatOptions) -> Result<Value, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader(name).map_err(|error| error.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .map_err(|error| error.to_string())?;
    let document = reader
        .read(source.as_bytes(), &options, &mut context)
        .map_err(|error| error.to_string())?;
    serde_json::from_slice(&folio_formats::json::encode(&document).unwrap())
        .map_err(|error| error.to_string())
}

fn contains_constructor(document: &Value, constructor: &str) -> bool {
    match document {
        Value::Object(object) => {
            object.get("t").and_then(Value::as_str) == Some(constructor)
                || object
                    .values()
                    .any(|value| contains_constructor(value, constructor))
        }
        Value::Array(items) => items
            .iter()
            .any(|value| contains_constructor(value, constructor)),
        _ => false,
    }
}

#[test]
fn commonmark_family_readers_parse_core_and_profile_specific_syntax() {
    let source = "<https://example.test/guide>\n\n*outer **nested** emphasis*\n\n| left | right |\n| --- | --- |\n| A | B |\n\n- [x] verify output\n\n<kbd>Ctrl+S</kbd>\n";
    for name in ["commonmark", "commonmark_x", "gfm"] {
        let document = read(name, source).unwrap();
        assert!(
            contains_constructor(&document, "Link"),
            "{name}: {document}"
        );
        assert!(
            contains_constructor(&document, "Emph"),
            "{name}: {document}"
        );
        assert!(
            contains_constructor(&document, "Strong"),
            "{name}: {document}"
        );
        assert!(
            contains_constructor(&document, "RawInline"),
            "{name}: {document}"
        );
        if name == "commonmark" {
            assert!(!contains_constructor(&document, "Table"));
            assert!(contains_constructor(&document, "BulletList"));
        } else {
            assert!(
                contains_constructor(&document, "Table"),
                "{name}: {document}"
            );
            assert!(
                contains_constructor(&document, "BulletList"),
                "{name}: {document}"
            );
        }
    }
}

#[test]
fn commonmark_family_matches_pandoc_314_reader_snapshots() {
    let source = include_str!("compat/common/reader/independent-commonmark.md");
    for (name, expected) in [
        (
            "commonmark",
            include_str!("compat/common/reader/independent-commonmark.expected.json"),
        ),
        (
            "commonmark_x",
            include_str!("compat/common/reader/independent-commonmark_x.expected.json"),
        ),
        (
            "gfm",
            include_str!("compat/common/reader/independent-gfm.expected.json"),
        ),
    ] {
        let actual = read(name, source).unwrap();
        let expected: Value = serde_json::from_str(expected).unwrap();
        assert_eq!(
            actual, expected,
            "{name} reader profile differs from Pandoc 3.14"
        );
    }
}

#[test]
fn commonmark_family_matches_pandoc_314_truncated_link_recovery() {
    let source = include_str!("compat/common/reader/truncated-link.md");
    for (name, expected) in [
        (
            "commonmark",
            include_str!("compat/common/reader/truncated-link-commonmark.expected.json"),
        ),
        (
            "commonmark_x",
            include_str!("compat/common/reader/truncated-link-commonmark_x.expected.json"),
        ),
        (
            "gfm",
            include_str!("compat/common/reader/truncated-link-gfm.expected.json"),
        ),
    ] {
        let actual = read(name, source).unwrap();
        let expected: Value = serde_json::from_str(expected).unwrap();
        assert_eq!(actual, expected, "{name} truncated-input recovery differs");
    }
}

#[test]
fn bare_uri_autolinking_is_enabled_only_for_gfm_by_default() {
    for name in ["commonmark", "commonmark_x", "gfm"] {
        let document = read(name, "Read https://example.test/guide now.\n").unwrap();
        assert_eq!(
            contains_constructor(&document, "Link"),
            name == "gfm",
            "{name}: {document}"
        );
    }
}

#[test]
fn strikeout_extension_override_matches_each_profile_default() {
    for (name, default_enabled) in [("commonmark", false), ("commonmark_x", true), ("gfm", true)] {
        let default = read(name, "~~marked~~\n").unwrap();
        assert_eq!(
            contains_constructor(&default, "Strikeout"),
            default_enabled,
            "{name} default: {default}"
        );
        let overridden = read_with_options(
            name,
            "~~marked~~\n",
            FormatOptions {
                extensions: vec![folio_formats::registry::ExtensionOverride {
                    name: "strikeout".into(),
                    enabled: !default_enabled,
                }],
                ..FormatOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            contains_constructor(&overridden, "Strikeout"),
            !default_enabled,
            "{name} override: {overridden}"
        );
    }
}

#[test]
fn commonmark_family_readers_handle_empty_and_truncated_input_without_panicking() {
    for name in ["commonmark", "commonmark_x", "gfm"] {
        let empty = read(name, "").unwrap();
        assert_eq!(empty["blocks"], serde_json::json!([]));
        let _ = read(name, "[unfinished](<https://example.test/\n");
    }
}
