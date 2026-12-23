use folio_core::model::{Document, MetaValue};
use folio_formats::registry::{Direction, ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions, csl};

macro_rules! fixture {
    ($name:literal) => {
        (
            include_str!(concat!("compat/csl/reader/", $name, ".csljson")),
            include_bytes!(concat!("compat/csl/reader/", $name, ".expected.json")).as_slice(),
        )
    };
}

fn expected(json: &[u8]) -> Document {
    folio_formats::json::decode(json).expect("pinned reference JSON decodes")
}

fn read_through_registry(source: &[u8], options: &FormatOptions) -> Result<Document, String> {
    let registry = FormatRegistry::builtins();
    registry
        .validate_options(Direction::Input, "csljson", options)
        .map_err(|error| error.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    registry
        .reader("csljson")
        .unwrap()
        .read(source, options, &mut context)
        .map_err(|error| error.to_string())
}

fn east_asian(enabled: bool) -> FormatOptions {
    FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "east_asian_line_breaks".into(),
            enabled,
        }],
        ..FormatOptions::default()
    }
}

#[test]
fn every_pinned_probe_matches_the_reference_document() {
    for (name, (source, json)) in [
        ("two-references", fixture!("two-references")),
        ("empty-list", fixture!("empty-list")),
        ("minimal", fixture!("minimal")),
        ("duplicate-id", fixture!("duplicate-id")),
        ("items-wrapper", fixture!("items-wrapper")),
        ("rich-text", fixture!("rich-text")),
        ("dates", fixture!("dates")),
        ("string-names", fixture!("string-names")),
        ("names", fixture!("names")),
        ("note-fields", fixture!("note-fields")),
        ("variables", fixture!("variables")),
        ("whitespace", fixture!("whitespace")),
        ("east-asian", fixture!("east-asian")),
        ("ordinary", fixture!("ordinary")),
    ] {
        assert_eq!(csl::read(source).unwrap(), expected(json), "{name}");
    }
}

#[test]
fn duplicate_identifiers_are_kept_in_order() {
    let (source, _) = fixture!("duplicate-id");
    let document = csl::read(source).unwrap();
    let Some(MetaValue::List(references)) = document.metadata.get("references") else {
        panic!("references must be a list");
    };
    let ids: Vec<&str> = references
        .iter()
        .map(|reference| match reference {
            MetaValue::Map(fields) => match fields.get("id") {
                Some(MetaValue::String(id)) => id.as_str(),
                other => panic!("id must be a string: {other:?}"),
            },
            other => panic!("reference must be a map: {other:?}"),
        })
        .collect();
    assert_eq!(ids, ["shared-key", "shared-key", "unique-key"]);
}

#[test]
fn malformed_inputs_report_the_reference_error() {
    for (source, message) in [
        (
            include_str!("compat/csl/reader/empty.csljson"),
            "Unexpected end-of-input, expecting JSON value",
        ),
        (
            include_str!("compat/csl/reader/truncated.csljson"),
            "Unexpected end-of-input, expecting , or }",
        ),
        (
            include_str!("compat/csl/reader/malformed-shape.csljson"),
            "Error in $: key \"items\" not found",
        ),
        (
            include_str!("compat/csl/reader/item-not-object.csljson"),
            "Error in $[1]: parsing Map failed, expected Object, but encountered String",
        ),
        (
            include_str!("compat/csl/reader/type-error.csljson"),
            "Error in $[0]: expected String or Number, but encountered Boolean",
        ),
    ] {
        let error = csl::read(source).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn east_asian_line_breaks_on_and_off_match_the_reference() {
    let (source, off) = fixture!("east-asian");
    let on = include_bytes!("compat/csl/reader/east-asian-extension-on.expected.json");
    assert_eq!(
        read_through_registry(source.as_bytes(), &east_asian(false)).unwrap(),
        expected(off)
    );
    assert_eq!(
        read_through_registry(source.as_bytes(), &east_asian(true)).unwrap(),
        expected(on)
    );
    assert_ne!(expected(off), expected(on));
}

#[test]
fn unknown_extensions_and_non_utf8_input_are_rejected() {
    let options = FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "smart".into(),
            enabled: true,
        }],
        ..FormatOptions::default()
    };
    assert!(read_through_registry(b"[]", &options).is_err());
    let error =
        read_through_registry(b"[{\"id\": \"\xff\"}]", &FormatOptions::default()).unwrap_err();
    assert!(error.contains("not UTF-8"), "{error}");
}

#[test]
fn deep_nesting_fails_cleanly_instead_of_overflowing() {
    let deep_json = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    let error = csl::read(&deep_json).unwrap_err().to_string();
    assert!(error.contains("nested more than"), "{error}");
    let deep_markup = format!(
        r#"[{{"id": "x", "title": "{}x{}"}}]"#,
        "<i>".repeat(5_000),
        "</i>".repeat(5_000)
    );
    let error = csl::read(&deep_markup).unwrap_err().to_string();
    assert!(error.contains("nested more than"), "{error}");
}

#[test]
fn malformed_inputs_never_panic() {
    for source in [
        "",
        " ",
        "[",
        "]",
        "{",
        "[{",
        "[{\"id\"",
        "[{\"id\":",
        "[{\"id\":\"a",
        "[{\"id\":1.",
        "[{\"id\":-}]",
        "[01]",
        "[1e]",
        "[\"\\u12\"]",
        "[\"\\ud800\"]",
        "[\"\\udc00x\"]",
        "[\"\\x\"]",
        "[{\"id\":\"a\"},]",
        "[] x",
        "null",
        "\"x\"",
        "{\"items\":3}",
        "[{\"issued\":{\"date-parts\":[[\"x\"]]}}]",
        "[{\"issued\":\"y\"}]",
        "[{\"issued\":\"-\"}]",
        "[{\"issued\":\"y-\"}]",
        "[{\"issued\":\"\u{e9}-\u{e9}\"}]",
        "[{\"author\":[{\"family\":1}]}]",
        "[{\"note\":\"{:\"}]",
        "[{\"note\":\"a:\"}]",
        "[{\"title\":\"<i><b>\\\"'\u{2018}\u{201c}\"}]",
        "[{\"volume\":1e999999999999}]",
        "[{\"volume\":-0e-99999999999999999999}]",
    ] {
        let _ = csl::read(source);
    }
}
