//! reStructuredText reader probes against pinned Pandoc 3.14 `-f rst -t json`
//! output.
//!
//! The expected files under `compat/rst/reader/` were captured from the
//! checksum-pinned reference; these tests compare offline, without Pandoc.
use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/rst/reader");

fn read_document(
    source: &[u8],
    options: &FormatOptions,
) -> Result<folio_core::model::Document, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("rst").map_err(|error| error.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .map_err(|error| error.to_string())?;
    reader
        .read(source, options, &mut context)
        .map_err(|error| error.to_string())
}

fn read_with(source: &[u8], options: &FormatOptions) -> Result<Value, String> {
    let document = read_document(source, options)?;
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

fn extension(name: &str, enabled: bool) -> FormatOptions {
    FormatOptions {
        extensions: vec![ExtensionOverride {
            name: name.to_owned(),
            enabled,
        }],
        ..FormatOptions::default()
    }
}

#[test]
fn custom_tab_options_are_available_through_the_direct_rst_reader_api() {
    let source = fixture("tabs.rst");
    assert_eq!(
        read_with(
            &source,
            &FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            }
        )
        .unwrap(),
        expected("tabs-width-8")
    );
    assert_eq!(
        read_with(
            &source,
            &FormatOptions {
                preserve_tabs: true,
                tab_stop: Some(8),
                ..FormatOptions::default()
            }
        )
        .unwrap(),
        expected("tabs-preserve")
    );
    assert!(
        read_with(
            &source,
            &FormatOptions {
                tab_stop: Some(0),
                ..FormatOptions::default()
            }
        )
        .unwrap_err()
        .contains("tab stop must be greater than zero")
    );
    assert!(
        read_with(
            b"\t",
            &FormatOptions {
                tab_stop: Some(usize::MAX),
                ..FormatOptions::default()
            }
        )
        .unwrap_err()
        .contains("64 MiB limit")
    );
}

#[test]
fn rst_fixtures_match_pinned_reference_json() {
    for name in [
        "empty",
        "minimal",
        "targets",
        "directives",
        "substitutions",
        "substituted-blocks",
        "substitutions-in-substitutions",
        "formulas-with-options",
        "footnotes",
        "headings",
        "lists",
        "tables",
        "inline",
        "interpreted-suffix",
        "escaped-opening-quote-link",
        "blocks",
        "truncated",
        "embedded-image",
        "east-asian",
        "identifiers",
    ] {
        let actual = read(&fixture(&format!("{name}.rst"))).unwrap();
        assert_eq!(actual, expected(name), "{name}.rst differs from reference");
    }
}

#[test]
fn standalone_fixtures_match_pinned_reference_json() {
    let options = FormatOptions {
        standalone: true,
        ..FormatOptions::default()
    };
    for name in ["targets", "ordinary"] {
        let actual = read_with(&fixture(&format!("{name}.rst")), &options).unwrap();
        assert_eq!(
            actual,
            expected(&format!("{name}.standalone")),
            "{name}.rst (standalone) differs from reference"
        );
    }
}

#[test]
fn extensions_match_reference_on_and_off() {
    let east_asian = fixture("east-asian.rst");
    assert_eq!(
        read_with(&east_asian, &extension("east_asian_line_breaks", true)).unwrap(),
        expected("east-asian-on")
    );
    assert_eq!(
        read_with(&east_asian, &extension("east_asian_line_breaks", false)).unwrap(),
        expected("east-asian")
    );
    let identifiers = fixture("identifiers.rst");
    for (name, enabled, snapshot) in [
        ("auto_identifiers", false, "identifiers-off"),
        ("auto_identifiers", true, "identifiers"),
        ("gfm_auto_identifiers", true, "identifiers-gfm"),
        ("ascii_identifiers", true, "identifiers-ascii"),
    ] {
        assert_eq!(
            read_with(&identifiers, &extension(name, enabled)).unwrap(),
            expected(snapshot),
            "{name}={enabled}"
        );
    }
    assert_ne!(expected("east-asian"), expected("east-asian-on"));
    assert_ne!(expected("identifiers"), expected("identifiers-off"));
}

#[test]
fn unknown_extensions_are_rejected_and_the_others_change_the_text() {
    let error = read_with(b"text\n", &extension("raw_html", true)).unwrap_err();
    assert!(error.contains("raw_html"), "{error}");
    let quoted = |enabled| {
        let options = extension("smart", enabled);
        read_with(b"\"text\"\n", &options).unwrap()["blocks"][0]["c"][0]["t"].clone()
    };
    assert_eq!(
        (quoted(true), quoted(false)),
        ("Quoted".into(), "Str".into())
    );
    let code = |enabled| {
        let options = extension("literate_haskell", enabled);
        read_with(b"> main\n", &options).unwrap()["blocks"][0]["t"].clone()
    };
    assert_eq!(
        (code(true), code(false)),
        ("CodeBlock".into(), "Para".into())
    );
}

#[test]
fn invalid_utf8_is_an_error() {
    let error = read(b"caf\xe9\n").unwrap_err();
    assert!(error.contains("UTF-8"), "{error}");
}

#[test]
fn embedded_images_are_stored_and_referenced_by_content_digest() {
    let document =
        read_document(&fixture("embedded-image.rst"), &FormatOptions::default()).unwrap();
    assert_eq!(document.media.len(), 1);
    assert_eq!(document.media_references.len(), 1);
    let reference = &document.media_references[0];
    let asset = document.media.get(&reference.digest).unwrap();
    assert_eq!(asset.bytes.as_ref(), b"hello");
    let expected_digest: [u8; 32] = Sha256::digest(b"hello").into();
    assert_eq!(reference.digest.0, expected_digest);
    assert_eq!(reference.logical_path, asset.logical_paths[0]);
}

/// Footnote bodies keep their own reference placeholders, as in Pandoc 3.14.
#[test]
fn references_inside_footnotes_stay_placeholders() {
    let value = read(b"Text [1]_.\n\n.. [1] See docs_.\n\n.. _docs: https://d.example/\n").unwrap();
    let note = &value["blocks"][0]["c"][1];
    assert_eq!(note["t"], "Note");
    assert_eq!(note["c"][0]["c"][2]["c"][2][0], "##REF##docs");
}

/// Pandoc leaves a link that leads nowhere and drops the note.
#[test]
fn notes_in_text_from_a_substitution_are_kept() {
    let value = read(&fixture("notes-in-substitutions.rst")).unwrap();
    assert!(value.to_string().contains("\"Note\""), "{value}");
}

#[test]
fn dates_stand_for_substitutions() {
    let value = read(&fixture("date.rst")).unwrap().to_string();
    assert!(value.contains("100%") && !value.contains("%d"), "{value}");
}

/// A small text cannot ask for unbounded memory by using a definition again.
#[test]
fn repeated_substitutions_reach_a_limit() {
    let words = "word ".repeat(20_000);
    let uses = 20_000;
    let chain: String = (0..uses)
        .map(|link| format!(".. |a{link}| replace:: |a{}|\n\n", (link + 1) % uses))
        .collect();
    let wide = "%999d".repeat(400_000);
    for source in [
        format!(".. |x| note:: {words}\n\n{}", "|x|\n\n".repeat(uses)),
        format!(".. |x| note:: {words}\n\n{}", "t |x|\n\n".repeat(uses)),
        format!("{chain}{}", "t |a0|\n\n".repeat(uses)),
        format!(".. date:: {wide}\n"),
    ] {
        let error = read_document(source.as_bytes(), &FormatOptions::default()).unwrap_err();
        assert!(error.contains("used many times"), "{error}");
    }
}

/// Deep nesting is a bounded error, never a stack overflow or panic.
#[test]
fn excessive_nesting_is_a_bounded_error() {
    // Thirty levels stay within serde_json's decoding recursion limit.
    let shallow = "- ".repeat(30) + "x\n";
    let result = read(shallow.as_bytes());
    assert!(result.is_ok(), "{result:?}");
    // The deepest accepted nesting fits a default 2 MiB test-thread stack.
    let deepest = "- ".repeat(63) + "x\n";
    assert!(read_document(deepest.as_bytes(), &FormatOptions::default()).is_ok());
    let deep = "- ".repeat(5000) + "x\n";
    assert!(read(deep.as_bytes()).unwrap_err().contains("nested deeper"));
    let mut quotes = String::new();
    for depth in 0..400 {
        quotes.push_str(&" ".repeat(depth));
        quotes.push_str("para\n\n");
    }
    assert!(
        read(quotes.as_bytes())
            .unwrap_err()
            .contains("nested deeper")
    );
}

#[test]
fn malformed_constructs_never_panic() {
    for source in [
        "+---+\n| a\n",
        "+",
        "=====\n",
        "..",
        ".. |",
        ".. |x| replace::",
        "`a <",
        "``",
        "[#",
        "- ",
        "1.",
        ":",
        "::",
        "|",
        "\\",
        "__ ",
        ".. _a:",
        "=====  =====\nx",
        "+--+--+\n|  |\n+--+--+\n",
    ] {
        assert!(read(source.as_bytes()).is_ok(), "{source:?}");
    }
}
