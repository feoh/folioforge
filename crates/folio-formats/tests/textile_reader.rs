//! Differential fixtures for the Textile reader.
//!
//! Every `*.expected.json` file was produced by the checksum-pinned Pandoc
//! 3.14 executable with `-f <format> -t json`; see
//! `compat/textile/reader/README.md`.
use folio_core::model::{Block, Document, Inline};
use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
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
        .validate_options(
            folio_formats::registry::Direction::Input,
            "textile",
            options,
        )
        .map_err(|error| error.to_string())?;
    registry
        .reader("textile")
        .unwrap()
        .read(source, options, &mut context())
        .map_err(|error| error.to_string())
}

fn assert_matches_reference(source: &[u8], expected: &[u8], options: &FormatOptions) {
    let document = read(source, options).expect("textile input parses");
    let expected = folio_formats::json::decode(expected).unwrap();
    assert_eq!(document.blocks, expected.blocks);
    assert_eq!(document.metadata, expected.metadata);
    assert_eq!(document.api_version, expected.api_version);
    // Textile images are references, never embedded payloads.
    assert!(document.media.is_empty());
    assert!(document.media_references.is_empty());
}

macro_rules! fixture {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("compat/textile/reader/", $name, ".textile")).as_slice(),
            include_bytes!(concat!("compat/textile/reader/", $name, ".expected.json")).as_slice(),
        )
    };
}

#[test]
fn reader_fixtures_match_pandoc_3_14() {
    for (name, source, expected) in [
        fixture!("attributed-heading"),
        fixture!("literal-asterisks"),
        fixture!("nested-list"),
        fixture!("image-link"),
        fixture!("escaped-table"),
        fixture!("empty"),
        fixture!("minimal"),
        fixture!("truncated"),
        fixture!("community-garden"),
        fixture!("extensions"),
    ] {
        eprintln!("fixture {name}");
        assert_matches_reference(source, expected, &FormatOptions::default());
    }
}

#[test]
fn tab_stop_and_preserve_tabs_match_pandoc_3_14() {
    let source = b"bc. A\tB\n";
    let expected = |code: &str| {
        serde_json::json!({
            "pandoc-api-version": [1, 23, 1, 2],
            "meta": {},
            "blocks": [{"t": "CodeBlock", "c": [["", [], []], code]}]
        })
    };
    for (tab_stop, preserve_tabs, expected_code) in [
        (Some(2), false, "A B"),
        (Some(8), false, "A   B"),
        (None, true, "A\\tB"),
    ] {
        let options = FormatOptions {
            tab_stop,
            preserve_tabs,
            ..FormatOptions::default()
        };
        let document = read(source, &options).unwrap();
        let actual: serde_json::Value =
            serde_json::from_slice(&folio_formats::json::encode(&document).unwrap()).unwrap();
        let expected = expected(&expected_code.replace("\\t", "\t"));
        assert_eq!(actual, expected);
    }
    let options = FormatOptions {
        tab_stop: Some(0),
        ..FormatOptions::default()
    };
    assert!(
        read(source, &options)
            .unwrap_err()
            .contains("greater than zero")
    );
    let options = FormatOptions {
        tab_stop: Some(usize::MAX),
        ..FormatOptions::default()
    };
    assert!(
        read(source, &options)
            .unwrap_err()
            .contains("normalized source exceeds")
    );
}

#[test]
fn extension_on_off_cases_match_pandoc_3_14() {
    let source = include_bytes!("compat/textile/reader/extensions.textile");
    let default = include_bytes!("compat/textile/reader/extensions.expected.json").as_slice();
    for (spec, expected) in [
        (
            vec![("smart", false)],
            include_bytes!("compat/textile/reader/extensions.minus-smart.expected.json").as_slice(),
        ),
        (vec![("smart", true)], default),
        (
            vec![("old_dashes", false)],
            include_bytes!("compat/textile/reader/extensions.minus-old_dashes.expected.json")
                .as_slice(),
        ),
        (vec![("old_dashes", true)], default),
        (
            vec![("auto_identifiers", false)],
            include_bytes!("compat/textile/reader/extensions.minus-auto_identifiers.expected.json")
                .as_slice(),
        ),
        (vec![("auto_identifiers", true)], default),
        (
            vec![("gfm_auto_identifiers", true)],
            include_bytes!(
                "compat/textile/reader/extensions.plus-gfm_auto_identifiers.expected.json"
            )
            .as_slice(),
        ),
        (vec![("gfm_auto_identifiers", false)], default),
        (
            vec![("ascii_identifiers", true)],
            include_bytes!("compat/textile/reader/extensions.plus-ascii_identifiers.expected.json")
                .as_slice(),
        ),
        (vec![("ascii_identifiers", false)], default),
        (
            vec![("east_asian_line_breaks", true)],
            include_bytes!(
                "compat/textile/reader/extensions.plus-east_asian_line_breaks.expected.json"
            )
            .as_slice(),
        ),
        (vec![("east_asian_line_breaks", false)], default),
        // Overrides apply in order: the last setting wins.
        (vec![("smart", false), ("smart", true)], default),
        (vec![("raw_tex", true), ("raw_tex", false)], default),
    ] {
        eprintln!("extensions {spec:?}");
        assert_matches_reference(source, expected, &options(&spec));
    }
}

#[test]
fn raw_tex_keeps_commands_and_unknown_extensions_are_rejected() {
    let document = read(b"a \\emph{x}\n", &options(&[("raw_tex", true)])).unwrap();
    let [Block::Para(inlines)] = document.blocks.as_slice() else {
        panic!("{:?}", document.blocks);
    };
    assert_eq!(
        inlines.last(),
        Some(&Inline::RawInline("latex".into(), "\\emph{x}".into()))
    );
    let error = read(b"x\n", &options(&[("bogus", true)])).unwrap_err();
    assert!(error.contains("bogus"), "{error}");
}

#[test]
fn unclosed_tt_reports_a_located_parse_error() {
    let source = include_bytes!("compat/textile/reader/unclosed-tt.textile");
    let error = read(source, &FormatOptions::default()).unwrap_err();
    assert!(error.contains("unexpected"), "{error}");
    assert!(error.contains("line 1, column 5"), "{error}");
}

#[test]
fn notes_keep_nested_blocks_and_hostile_input_terminates() {
    let document = read(
        b"See[1].\n\nfn1. A *note* with \"a link\":http://example.org.\n",
        &FormatOptions::default(),
    )
    .unwrap();
    let [Block::Para(inlines)] = document.blocks.as_slice() else {
        panic!("expected one paragraph: {:?}", document.blocks);
    };
    assert!(
        inlines
            .iter()
            .any(|inline| matches!(inline, Inline::Note(blocks) if !blocks.is_empty()))
    );
    for source in [
        "fn1. see [1] again\n\nx[1]\n".to_owned(),
        "[".repeat(5_000) + "*a*" + &"]".repeat(5_000),
        "*".repeat(5_000),
        "|".repeat(5_000),
        "\"".repeat(2_000) + "x",
        "<pre>".repeat(1_000),
        "# ".repeat(1_000),
        // Pandoc 3.14 does not finish this line in reasonable time (its
        // backtracking is exponential); Folioforge remembers failed attempts.
        "*a _b +c -d ^e ~f %g \"h ".repeat(40),
    ] {
        let _ = read(source.as_bytes(), &FormatOptions::default());
    }
    assert!(read(&[0xff, 0xfe], &FormatOptions::default()).is_err());
}
