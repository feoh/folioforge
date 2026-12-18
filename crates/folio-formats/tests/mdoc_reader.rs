//! mdoc reader probes against pinned Pandoc 3.14 `-f mdoc -t json` output.
//!
//! The expected files under `compat/mdoc/reader/` were captured from the
//! checksum-pinned reference; these tests compare offline, without Pandoc.
use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;
use std::path::Path;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/mdoc/reader");

fn read_with(source: &[u8], options: &FormatOptions) -> Result<Value, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("mdoc").map_err(|error| error.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .map_err(|error| error.to_string())?;
    let document = reader
        .read(source, options, &mut context)
        .map_err(|error| error.to_string())?;
    serde_json::from_slice(&folio_formats::json::encode(&document).unwrap())
        .map_err(|error| error.to_string())
}

fn read(source: &[u8]) -> Result<Value, String> {
    read_with(source, &FormatOptions::default())
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

fn expected(name: &str) -> Value {
    serde_json::from_slice(&fixture(&format!("{name}.expected.json"))).unwrap()
}

fn east_asian(enabled: bool) -> FormatOptions {
    FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "east_asian_line_breaks".to_owned(),
            enabled,
        }],
        ..FormatOptions::default()
    }
}

#[test]
fn mdoc_fixtures_match_pinned_reference_json() {
    for name in [
        "empty",
        "minimal",
        "synopsis",
        "header",
        "header-minimal",
        "nested-lists",
        "punctuation",
        "displays",
        "recovery",
        "library",
        "line-joins",
        "ordinary",
        "east-asian",
    ] {
        let actual = read(&fixture(&format!("{name}.mdoc"))).unwrap();
        assert_eq!(
            actual,
            expected(name),
            "{name}.mdoc differs from the reference"
        );
    }
}

#[test]
fn mdoc_tab_options_match_pandoc_314() {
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
        assert_eq!(
            read_with(&fixture("tab-options.mdoc"), &options).unwrap(),
            expected(expected_name),
            "{expected_name}"
        );
    }
}

#[test]
fn mdoc_tab_options_normalize_bom_crlf_and_reject_invalid_widths() {
    let source = String::from_utf8(fixture("tab-options.mdoc")).unwrap();
    let source = format!("\u{feff}{}", source.replace('\n', "\r\n"));
    let expected = expected("tab-options.default");
    assert_eq!(
        read_with(source.as_bytes(), &FormatOptions::default()).unwrap(),
        expected
    );
    for tab_stop in [Some(0), Some(usize::MAX)] {
        let options = FormatOptions {
            tab_stop,
            ..FormatOptions::default()
        };
        assert!(read_with(b".Bd -literal\na\tb\n.Ed\n", &options).is_err());
    }
}

#[test]
fn east_asian_line_breaks_has_no_effect_on_or_off() {
    let source = fixture("east-asian.mdoc");
    assert_eq!(
        read_with(&source, &east_asian(true)).unwrap(),
        expected("east-asian.extension-on")
    );
    assert_eq!(
        read_with(&source, &east_asian(false)).unwrap(),
        expected("east-asian")
    );
}

#[test]
fn unknown_extensions_are_rejected() {
    let options = FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "smart".to_owned(),
            enabled: true,
        }],
        ..FormatOptions::default()
    };
    assert!(
        FormatRegistry::builtins()
            .validate_options(folio_formats::registry::Direction::Input, "mdoc", &options)
            .is_err()
    );
}

#[test]
fn malformed_sources_are_errors_like_the_reference() {
    for name in ["truncated.mdoc", "malformed-prologue.mdoc"] {
        let error = read(&fixture(name)).unwrap_err();
        assert!(error.contains("unexpected"), "{name}: {error}");
    }
    for source in [
        &b".Sh NAME\n.Nm foo\n"[..],
        b".Bd\nx\n.Ed\n",
        b".Bl -bullet\n.It extra\n.El\n",
        b".Ar \"unterminated\n",
        b".  Ar x\n",
        b".Xr ls\n",
        b".Bd -literal\n.Bl -tag\n.El\n.Ed\n",
    ] {
        let error = read(source).unwrap_err();
        assert!(error.contains("unexpected"), "{source:?}: {error}");
    }
}

#[test]
fn hostile_inputs_never_panic() {
    let deep = ".Bl -bullet\n.It\n".repeat(200);
    assert!(read(deep.as_bytes()).unwrap_err().contains("nesting"));
    for source in [
        &b"\\"[..],
        b"\\(",
        b"\\[",
        b".Op ( ( (",
        b".Fl Fl Fl",
        b".Sh",
        b".Nm\n.Nm \"\" , ,",
        b".Bl -tag\n.It Xo\n",
        b"\xef\xbb\xbf.Dd\r\n.Dt A 1\r\n.Os\r\n",
        b".Ex -std\n.Rv -std\n",
        b".Lk\n",
    ] {
        let _ = read(source);
    }
    assert!(read(b"\xff").is_err());
}
