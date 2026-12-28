use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;

fn read(source: &[u8], options: FormatOptions) -> Result<Value, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("djot").map_err(|error| error.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .map_err(|error| error.to_string())?;
    let document = reader
        .read(source, &options, &mut context)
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
fn djot_reader_parses_document_structure_and_inline_markup() {
    let source = b"# A heading\n\nA _marked_ paragraph with [a link](https://example.test).\n\n- one\n- two\n";
    let document = read(source, FormatOptions::default()).unwrap();
    for constructor in ["Header", "Para", "Emph", "Link", "BulletList"] {
        assert!(
            contains_constructor(&document, constructor),
            "missing {constructor} in {document}"
        );
    }
}

#[test]
fn djot_reader_rejects_invalid_utf8_and_records_source_positions() {
    assert!(
        read(&[0xff], FormatOptions::default())
            .unwrap_err()
            .contains("not UTF-8")
    );

    let mut options = FormatOptions::default();
    options.extensions.push(ExtensionOverride {
        name: "sourcepos".into(),
        enabled: true,
    });
    let native = read(b"> a *b*\n\nc *d `e` f\n", options)
        .unwrap()
        .to_string();
    for range in ["1:1-1:7", "1:3-1:4", "1:5-1:7", "3:1-4:0", "3:1-3:10"] {
        assert!(native.contains(range), "{range} in {native}");
    }
}

#[test]
fn djot_tab_options_match_pandoc_314() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let fixture = base.join("tests/compat/djot/reader/tab-options.djot");
    let source = std::fs::read(fixture).unwrap();
    for (options, expected_name) in [
        (
            FormatOptions::default(),
            "tab-options.default.expected.json",
        ),
        (
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
            "tab-options.stop-2.expected.json",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
            "tab-options.stop-8.expected.json",
        ),
        (
            FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            "tab-options.preserve.expected.json",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                preserve_tabs: false,
                ..FormatOptions::default()
            },
            "tab-options.preserve-false-stop-8.expected.json",
        ),
    ] {
        let expected_path = base.join("tests/compat/djot/reader").join(expected_name);
        let expected: Value =
            serde_json::from_slice(&std::fs::read(expected_path).unwrap()).unwrap();
        assert_eq!(read(&source, options).unwrap(), expected, "{expected_name}");
    }
}

#[test]
fn djot_tab_options_handle_bom_crlf_unicode_and_invalid_widths() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let source = std::fs::read(base.join("tests/compat/djot/reader/tab-options.djot")).unwrap();
    let source = std::str::from_utf8(&source).unwrap().replace('\n', "\r\n");
    let source = format!("\u{feff}{source}");
    let expected: Value = serde_json::from_slice(
        &std::fs::read(base.join("tests/compat/djot/reader/tab-options.stop-8.expected.json"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        read(
            source.as_bytes(),
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            }
        )
        .unwrap(),
        expected
    );
    assert!(
        read(
            b"\tcode\n",
            FormatOptions {
                tab_stop: Some(0),
                ..FormatOptions::default()
            }
        )
        .unwrap_err()
        .contains("tab stop must be greater than zero")
    );
    assert!(
        read(
            b"\tcode\n",
            FormatOptions {
                tab_stop: Some(usize::MAX),
                ..FormatOptions::default()
            }
        )
        .unwrap_err()
        .contains("expanded markdown input exceeds the 128 MiB source limit")
    );
}

#[test]
fn djot_reader_stores_embedded_image_media_in_the_conversion_context() {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("djot").unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let document = reader
        .read(
            b"![a pixel](data:image/png;base64,aGVsbG8=)",
            &FormatOptions::default(),
            &mut context,
        )
        .unwrap();
    assert_eq!(document.media.len(), 1);
    assert_eq!(document.media_references.len(), 1);
    assert_eq!(document.media.total_bytes(), 5);
}

#[test]
fn djot_reader_accepts_its_supported_extension() {
    let mut options = FormatOptions::default();
    options.extensions.push(ExtensionOverride {
        name: "east_asian_line_breaks".into(),
        enabled: true,
    });
    assert!(read("日文\nテキスト\n".as_bytes(), options).is_ok());
}
