//! Differential fixtures for the native reader.
//!
//! Every `*.expected.json` file was produced by the checksum-pinned Pandoc
//! 3.14 executable with `-f <format> -t json`; see
//! `compat/native/reader/README.md`.
use folio_core::model::Document;
use folio_formats::registry::{Direction, ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;
use std::path::PathBuf;

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

fn options(spec: &[(&str, bool)]) -> FormatOptions {
    FormatOptions {
        extensions: spec
            .iter()
            .map(|(name, enabled)| ExtensionOverride {
                name: (*name).to_owned(),
                enabled: *enabled,
            })
            .collect(),
        ..FormatOptions::default()
    }
}

fn read(source: &[u8], options: &FormatOptions) -> Result<Document, String> {
    let registry = FormatRegistry::builtins();
    registry
        .validate_options(Direction::Input, "native", options)
        .map_err(|error| error.to_string())?;
    registry
        .reader("native")
        .unwrap()
        .read(source, options, &mut context())
        .map_err(|error| error.to_string())
}

/// Compare as JSON values so that a `NaN` column width (JSON `null`) is
/// compared like every other value.
fn assert_matches_reference(name: &str, source: &[u8], expected: &[u8], options: &FormatOptions) {
    let document = read(source, options).unwrap_or_else(|error| panic!("{name}: {error}"));
    let actual: Value =
        serde_json::from_slice(&folio_formats::json::encode(&document).unwrap()).unwrap();
    let expected: Value = serde_json::from_slice(expected).unwrap();
    assert_eq!(actual, expected, "{name}");
    // Native input refers to images by path or URL; it never embeds media.
    assert!(document.media.is_empty(), "{name}");
    assert!(document.media_references.is_empty(), "{name}");
}

macro_rules! fixture {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("compat/native/reader/", $name, ".native")).as_slice(),
            include_bytes!(concat!("compat/native/reader/", $name, ".expected.json")).as_slice(),
        )
    };
}

macro_rules! failing {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("compat/native/reader/", $name, ".native")).as_slice(),
        )
    };
}

#[test]
fn reader_fixtures_match_pandoc_3_14() {
    for (name, source, expected) in [
        fixture!("standalone-metadata"),
        fixture!("block-list"),
        fixture!("single-block"),
        fixture!("inline-list"),
        fixture!("single-inline"),
        fixture!("minimal"),
        fixture!("string-escapes"),
        fixture!("whitespace"),
        fixture!("latin1"),
        fixture!("nested-table"),
        fixture!("precedence"),
        fixture!("east-asian"),
        fixture!("trail-log"),
    ] {
        assert_matches_reference(name, source, expected, &FormatOptions::default());
    }
}

#[test]
fn native_tab_options_match_pandoc_314_and_normalize_bom_crlf() {
    let source = include_bytes!("compat/native/reader/tab-options.native");
    let cases = [
        (
            FormatOptions::default(),
            include_bytes!("compat/native/reader/tab-options.default.expected.json").as_slice(),
        ),
        (
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
            include_bytes!("compat/native/reader/tab-options.stop-2.expected.json").as_slice(),
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
            include_bytes!("compat/native/reader/tab-options.stop-8.expected.json").as_slice(),
        ),
        (
            FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            include_bytes!("compat/native/reader/tab-options.preserve.expected.json").as_slice(),
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                preserve_tabs: false,
                ..FormatOptions::default()
            },
            include_bytes!("compat/native/reader/tab-options.preserve-false-stop-8.expected.json")
                .as_slice(),
        ),
    ];
    for (options, expected) in cases {
        assert_matches_reference("tab options", source, expected, &options);
    }
    let bom_crlf = format!(
        "\u{feff}{}",
        String::from_utf8(source.to_vec())
            .unwrap()
            .replace('\n', "\r\n")
    );
    assert_matches_reference(
        "BOM/CRLF",
        bom_crlf.as_bytes(),
        include_bytes!("compat/native/reader/tab-options.default.expected.json"),
        &FormatOptions::default(),
    );
    assert!(
        read(
            source,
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
fn inputs_pandoc_cannot_read_are_errors() {
    for (name, source) in [
        failing!("empty"),
        failing!("truncated"),
        failing!("record-order"),
        failing!("unparenthesized-argument"),
        failing!("trailing-comment"),
        failing!("unterminated-string"),
    ] {
        let error = read(source, &FormatOptions::default()).unwrap_err();
        assert!(
            error.starts_with("native: couldn't read native"),
            "{name}: {error}"
        );
    }
    let error = read(
        include_bytes!("compat/native/reader/truncated.native"),
        &FormatOptions::default(),
    )
    .unwrap_err();
    assert_eq!(
        error,
        "native: couldn't read native: line 3, column 1: expected ',' or ']', found end of input"
    );
}

#[test]
fn east_asian_line_breaks_on_off_match_pandoc_3_14() {
    let source = include_bytes!("compat/native/reader/east-asian.native");
    let default = include_bytes!("compat/native/reader/east-asian.expected.json").as_slice();
    let enabled =
        include_bytes!("compat/native/reader/east-asian.plus-east_asian_line_breaks.expected.json")
            .as_slice();
    assert_ne!(default, enabled);
    for (spec, expected) in [
        (vec![], default),
        (vec![("east_asian_line_breaks", false)], default),
        (vec![("east_asian_line_breaks", true)], enabled),
        (
            vec![
                ("east_asian_line_breaks", true),
                ("east_asian_line_breaks", false),
            ],
            default,
        ),
    ] {
        assert_matches_reference("east-asian", source, expected, &options(&spec));
    }
}

#[test]
fn extensions_pandoc_rejects_for_native_are_rejected() {
    for name in ["smart", "auto_identifiers", "raw_html"] {
        let error = read(b"[]", &options(&[(name, true)])).unwrap_err();
        assert!(error.contains("unknown extension"), "{name}: {error}");
    }
}

#[test]
fn every_truncation_of_a_fixture_is_handled_without_panicking() {
    for source in [
        include_str!("compat/native/reader/string-escapes.native"),
        include_str!("compat/native/reader/precedence.native"),
        include_str!("compat/native/reader/nested-table.native"),
    ] {
        for (index, _) in source.char_indices() {
            let _ = read(&source.as_bytes()[..index], &FormatOptions::default());
        }
    }
}

#[test]
fn deep_nesting_is_bounded_and_reported() {
    // A deliberately small thread must suffice at the nesting limit even in
    // debug builds. Linux frames fit 2 MiB; macOS and Windows debug frames
    // are larger, so they get the same 8 MiB the test harness grants test
    // threads through .cargo/config.toml.
    #[cfg(target_os = "linux")]
    let stack_size = 2 * 1024 * 1024;
    #[cfg(not(target_os = "linux"))]
    let stack_size = 8 * 1024 * 1024;
    std::thread::Builder::new()
        .stack_size(stack_size)
        .spawn(|| {
            let within = format!("{}{}", "[".repeat(1000), "]".repeat(1000));
            assert!(
                read(within.as_bytes(), &FormatOptions::default())
                    .unwrap_err()
                    .contains("expected a Block constructor")
            );
            let emphasis = format!(
                "Para [{}Str \"deep\"{}]",
                "Emph [".repeat(1000),
                "]".repeat(1000)
            );
            assert!(read(emphasis.as_bytes(), &FormatOptions::default()).is_ok());
            for hostile in [
                format!("{}{}", "[".repeat(100_000), "]".repeat(100_000)),
                format!("Para [{}]", "Emph [".repeat(100_000)),
                format!("{}Space", "(".repeat(100_000)),
            ] {
                let error = read(hostile.as_bytes(), &FormatOptions::default()).unwrap_err();
                assert!(error.contains("nesting limit 1024 exceeded"), "{error}");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
