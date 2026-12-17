//! TWiki reader probes against pinned Pandoc 3.14 `-f twiki -t json` output.
//!
//! The expected files under `compat/twiki/reader/` were captured from the
//! checksum-pinned reference; these tests compare offline, without Pandoc.
use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;
use std::path::Path;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/twiki/reader");

fn read_with(source: &[u8], options: &FormatOptions) -> Result<Value, String> {
    let document = read_document(source, options)?;
    serde_json::from_slice(&folio_formats::json::encode(&document).unwrap())
        .map_err(|error| error.to_string())
}

fn read_document(
    source: &[u8],
    options: &FormatOptions,
) -> Result<folio_core::model::Document, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry
        .reader("twiki")
        .map_err(|error| error.to_string())?;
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

fn read(source: &[u8]) -> Result<Value, String> {
    read_with(source, &FormatOptions::default())
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

fn expected(name: &str) -> Value {
    serde_json::from_slice(&fixture(&format!("{name}.expected.json"))).unwrap()
}

fn assert_matches_reference(source: &str, expected_name: &str, options: &FormatOptions) {
    let actual = read_with(&fixture(&format!("{source}.twiki")), options).unwrap();
    assert_eq!(
        actual,
        expected(expected_name),
        "{source}.twiki differs from {expected_name}.expected.json"
    );
}

fn extensions(spec: &[(&str, bool)]) -> FormatOptions {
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

#[test]
fn tab_stop_and_preserve_tabs_match_pandoc_3_14() {
    let source = b"<verbatim>\na\tb\n</verbatim>\n";
    for (tab_stop, preserve_tabs, code) in [
        (Some(2), false, "a b"),
        (Some(8), false, "a       b"),
        (None, true, "a\tb"),
    ] {
        let options = FormatOptions {
            tab_stop,
            preserve_tabs,
            ..FormatOptions::default()
        };
        let actual = read_with(source, &options).unwrap();
        let expected = serde_json::json!({
            "pandoc-api-version": [1, 23, 1, 2],
            "meta": {},
            "blocks": [{"t": "CodeBlock", "c": [["", [], []], code]}]
        });
        assert_eq!(actual, expected);
    }
    let options = FormatOptions {
        tab_stop: Some(0),
        ..FormatOptions::default()
    };
    assert!(
        read_with(source, &options)
            .unwrap_err()
            .contains("greater than zero")
    );
}

#[test]
fn twiki_fixtures_match_pinned_reference_json() {
    for name in [
        "empty",
        "minimal",
        "headings",
        "wikiwords",
        "links",
        "indentation",
        "verbatim",
        "nested",
        "truncated",
        "ordinary",
        "identifiers",
    ] {
        assert_matches_reference(name, name, &FormatOptions::default());
    }
}

#[test]
fn auto_identifier_extensions_match_reference_on_and_off() {
    assert_matches_reference(
        "identifiers",
        "identifiers-no-auto",
        &extensions(&[("auto_identifiers", false)]),
    );
    assert_matches_reference(
        "identifiers",
        "identifiers-gfm",
        &extensions(&[("gfm_auto_identifiers", true)]),
    );
    // Ordered overrides: the last setting wins, as in Pandoc.
    assert_matches_reference(
        "identifiers",
        "identifiers",
        &extensions(&[("auto_identifiers", false), ("auto_identifiers", true)]),
    );
    // east_asian_line_breaks has no observable effect: the reader emits no
    // soft breaks. Disabling smart/ascii_identifiers is the default.
    assert_matches_reference(
        "identifiers",
        "identifiers",
        &extensions(&[
            ("east_asian_line_breaks", true),
            ("smart", false),
            ("ascii_identifiers", false),
        ]),
    );
}

#[test]
fn unimplemented_extensions_are_rejected_not_ignored() {
    for name in ["smart", "ascii_identifiers"] {
        let error = read_with(b"text\n", &extensions(&[(name, true)])).unwrap_err();
        assert!(error.contains("not implemented"), "{name}: {error}");
    }
    assert!(
        read_with(b"text\n", &extensions(&[("raw_html", true)]))
            .unwrap_err()
            .contains("unknown extension")
    );
}

#[test]
fn html_element_across_blank_line_is_an_error_like_the_reference() {
    let error = read(&fixture("malformed.twiki")).unwrap_err();
    assert!(error.contains("unexpected"), "{error}");
}

#[test]
fn crlf_bom_and_non_utf8_input_are_handled() {
    assert_eq!(
        read(b"\xef\xbb\xbf---+ Title\r\n   * a\r\n   * b\r\n").unwrap(),
        read(b"---+ Title\n   * a\n   * b\n").unwrap()
    );
    assert!(read(b"\xff\n").unwrap_err().contains("not UTF-8"));
}

#[test]
fn pathological_nesting_fails_cleanly_and_unclosed_markup_stays_fast() {
    let deep = format!("{}x\n", "<b>".repeat(1000));
    assert!(read(deep.as_bytes()).unwrap_err().contains("nesting"));
    let quotes = "<blockquote>\n".repeat(1000);
    assert!(read(quotes.as_bytes()).unwrap_err().contains("nesting"));
    // Unclosed alternating delimiters and deep lists are exponential in a
    // naive backtracking port; memoization keeps them linear-ish.
    let marks: String = (0..300)
        .map(|index| if index % 2 == 0 { "*w " } else { "_w " })
        .collect();
    let started = std::time::Instant::now();
    assert!(read(format!("{marks}x_*_*\n").as_bytes()).is_ok());
    let lists: String = (1..=60)
        .map(|depth| format!("{}* x\n", "   ".repeat(depth)))
        .collect();
    // Checked on the document: 60 list levels exceed serde_json's own
    // recursion limit when re-parsing the encoded JSON.
    let nested = read_document(lists.as_bytes(), &FormatOptions::default());
    assert!(nested.is_ok(), "{:?}", nested.err());
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}

#[test]
fn arbitrary_token_soup_never_panics() {
    const TOKENS: &[&str] = &[
        "---+ ",
        "   * ",
        "      1. ",
        "   $ ",
        ": ",
        "|",
        "*",
        "_",
        "__",
        "=",
        "==",
        "[[",
        "]]",
        "][",
        "<b>",
        "</b>",
        "<verbatim>",
        "</verbatim>",
        "<blockquote>\n",
        "</blockquote>\n",
        "<noautolink>\n",
        "</noautolink>\n",
        "<code>",
        "</code>",
        "<nop>",
        "!",
        "%BR%",
        "%X{\"a\" k=\"v\"}%",
        "WikiWord",
        "http://x.test/a",
        "a@b.test",
        "&amp;",
        " ",
        "\n",
        "\n\n",
        "\t",
        "\\\n",
        "<!--",
        "-->",
        "\r",
    ];
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    for _ in 0..400 {
        let mut source = String::new();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        for _ in 0..(state % 30) {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            source.push_str(TOKENS[(state % TOKENS.len() as u64) as usize]);
        }
        let outcome = std::panic::catch_unwind(|| read(source.as_bytes()));
        assert!(outcome.is_ok(), "panicked on {source:?}");
    }
}
