//! txt2tags reader probes against pinned Pandoc 3.14 `-f t2t -t json` output.
//!
//! The expected files under `compat/t2t/reader/` were captured from the
//! checksum-pinned reference (see that directory's README); these tests
//! compare offline, without Pandoc.
use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;
use std::path::Path;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/t2t/reader");

fn read_document(
    source: &[u8],
    options: &FormatOptions,
    identity: Option<&str>,
) -> Result<folio_core::model::Document, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("t2t").map_err(|error| error.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: identity.map(str::to_owned),
    })
    .map_err(|error| error.to_string())?;
    reader
        .read(source, options, &mut context)
        .map_err(|error| error.to_string())
}

fn read_with(
    source: &[u8],
    options: &FormatOptions,
    identity: Option<&str>,
) -> Result<Value, String> {
    let document = read_document(source, options, identity)?;
    serde_json::from_slice(&folio_formats::json::encode(&document).unwrap())
        .map_err(|error| error.to_string())
}

fn read(source: &[u8]) -> Result<Value, String> {
    read_with(source, &FormatOptions::default(), None)
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

fn expected(name: &str) -> Value {
    serde_json::from_slice(&fixture(&format!("{name}.expected.json"))).unwrap()
}

/// Read `source.t2t` the way the differential runner does: the input path
/// is the bare file name (the reference runs from the fixture directory).
fn assert_matches_reference(source: &str, expected_name: &str, options: &FormatOptions) {
    let file = format!("{source}.t2t");
    let actual = read_with(&fixture(&file), options, Some(&file)).unwrap();
    assert_eq!(
        actual,
        expected(expected_name),
        "{file} differs from {expected_name}.expected.json"
    );
}

fn standalone() -> FormatOptions {
    FormatOptions {
        standalone: true,
        ..FormatOptions::default()
    }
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
fn t2t_fixtures_match_pinned_reference_json() {
    for name in [
        "empty",
        "minimal",
        "header",
        "headerless",
        "headings",
        "nested-lists",
        "inline-marks",
        "tables",
        "blocks",
        "links",
        "truncated",
        "east-asian",
    ] {
        assert_matches_reference(name, name, &FormatOptions::default());
    }
}

#[test]
fn standalone_reads_the_header_and_settings_like_the_reference() {
    for name in ["header", "headerless", "title-only", "ordinary"] {
        assert_matches_reference(name, &format!("{name}.standalone"), &standalone());
    }
}

#[test]
fn truncated_header_is_an_error_like_the_reference() {
    let error = read_with(&fixture("malformed-header.t2t"), &standalone(), None).unwrap_err();
    assert!(error.contains("unexpected end of input"), "{error}");
    assert!(error.contains("line 3, column 1"), "{error}");
    // Without -s the same text is an ordinary paragraph.
    assert!(read(&fixture("malformed-header.t2t")).is_ok());
}

#[test]
fn east_asian_line_breaks_on_and_off_match_the_reference() {
    assert_matches_reference(
        "east-asian",
        "east-asian-breaks",
        &extensions(&[("east_asian_line_breaks", true)]),
    );
    assert_matches_reference(
        "east-asian",
        "east-asian",
        &extensions(&[
            ("east_asian_line_breaks", true),
            ("east_asian_line_breaks", false),
        ]),
    );
    assert!(
        read_with(b"x\n", &extensions(&[("smart", true)]), None)
            .unwrap_err()
            .contains("unknown extension")
    );
}

#[test]
fn infile_macro_uses_the_source_identity_or_stdin_dash() {
    let text = |value: Value| value["blocks"][0]["c"][0]["c"].as_str().unwrap().to_owned();
    assert_eq!(text(read(b"%%infile\n").unwrap()), "-");
    assert_eq!(
        text(read_with(b"%%infile\n", &FormatOptions::default(), Some("dir/a.t2t")).unwrap()),
        "dir/a.t2t"
    );
    assert_eq!(text(read(b"%%outfile x\n").unwrap()), "");
}

#[test]
fn crlf_bom_and_non_utf8_input_are_handled() {
    assert_eq!(
        read(b"\xef\xbb\xbf= Title =\r\n- a\r\n- b\r\n").unwrap(),
        read(b"= Title =\n- a\n- b\n").unwrap()
    );
    assert!(read(b"caf\xe9\n").unwrap_err().contains("not UTF-8"));
}

#[test]
fn pathological_input_fails_cleanly_or_stays_fast() {
    let started = std::time::Instant::now();
    let lists: String = (0..400)
        .map(|depth| format!("{}- x\n", "  ".repeat(depth)))
        .collect();
    assert!(read(lists.as_bytes()).unwrap_err().contains("nesting"));
    let quotes: String = (0..400)
        .map(|depth| format!("{}q\n", "\t".repeat(depth)))
        .collect();
    assert!(read(quotes.as_bytes()).unwrap_err().contains("nesting"));
    // Moderately deep lists: the reference is exponential here; the memo
    // keeps the port fast. Checked on the document, because deep nesting
    // exceeds serde_json's recursion limit when re-parsing the JSON.
    let nested: String = (0..60)
        .map(|depth| format!("{}- x\n", "  ".repeat(depth)))
        .collect();
    assert!(read_document(nested.as_bytes(), &FormatOptions::default(), None).is_ok());
    let unclosed = "**a //b __c --d ".repeat(2000);
    assert!(read(unclosed.as_bytes()).is_ok());
    assert!(read("[".repeat(20_000).as_bytes()).is_ok());
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
}

#[test]
fn arbitrary_token_soup_never_panics() {
    const TOKENS: &[&str] = &[
        "= ",
        "== ",
        "+ ",
        "- ",
        "  - ",
        ": ",
        "\t",
        " ",
        "\n",
        "\n\n",
        "**",
        "//",
        "__",
        "--",
        "``",
        "\"\"",
        "''",
        "```",
        "\"\"\"",
        "'''",
        "%%%",
        "%",
        "%%date",
        "%%infile(",
        ")",
        "%!",
        "x: ",
        "|",
        "|| ",
        "[",
        "]",
        "[a b]",
        "[x.png]",
        "http://x.y/z",
        "www.",
        "a@b.c",
        "?",
        "q=1&",
        "word",
        "漢字",
        "====================",
        "\r",
    ];
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    for round in 0..400 {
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
        let options = if round % 2 == 0 {
            FormatOptions::default()
        } else {
            standalone()
        };
        let outcome =
            std::panic::catch_unwind(|| read_with(source.as_bytes(), &options, Some("soup.t2t")));
        assert!(outcome.is_ok(), "panicked on {source:?}");
    }
}
