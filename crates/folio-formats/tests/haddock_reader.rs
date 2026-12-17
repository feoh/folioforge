//! Haddock reader probes against pinned Pandoc 3.14 `-f haddock -t json` output.
//!
//! The expected files under `compat/haddock/reader/` were captured from the
//! checksum-pinned reference; these tests compare offline, without Pandoc.
use folio_core::model::Document;
use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;
use std::path::Path;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/haddock/reader");

fn read_document(source: &[u8], options: &FormatOptions) -> Result<Document, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry
        .reader("haddock")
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

fn east_asian(enabled: bool) -> FormatOptions {
    FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "east_asian_line_breaks".to_owned(),
            enabled,
        }],
        ..FormatOptions::default()
    }
}

fn tab_options(tab_stop: Option<usize>, preserve_tabs: bool) -> FormatOptions {
    FormatOptions {
        tab_stop,
        preserve_tabs,
        ..FormatOptions::default()
    }
}

#[test]
fn haddock_fixtures_match_pinned_reference_json() {
    for name in [
        "empty",
        "minimal",
        "identifiers",
        "links",
        "code",
        "escapes",
        "inline",
        "lists",
        "headers-tables",
        "truncated",
        "east-asian",
        "ordinary",
    ] {
        let actual = read(&fixture(&format!("{name}.haddock"))).unwrap();
        assert_eq!(
            actual,
            expected(name),
            "{name}.haddock differs from reference"
        );
    }
}

#[test]
fn east_asian_line_breaks_matches_reference_on_and_off() {
    let source = fixture("east-asian.haddock");
    assert_eq!(
        read_with(&source, &east_asian(true)).unwrap(),
        expected("east-asian-on")
    );
    assert_eq!(
        read_with(&source, &east_asian(false)).unwrap(),
        expected("east-asian")
    );
    assert_ne!(expected("east-asian"), expected("east-asian-on"));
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
        read_with(b"text\n", &options)
            .unwrap_err()
            .contains("unknown extension")
    );
}

/// Identifiers and module names are `Code` with Haskell classes, never
/// `Link`; only URLs become links.
#[test]
fn identifiers_and_modules_are_code_and_urls_are_links() {
    let value = read(b"'Data.Map.insert' \"Data.Map\" <https://x.test/ label>\n").unwrap();
    let para = &value["blocks"][0]["c"];
    assert_eq!(para[0]["t"], "Code");
    assert_eq!(
        para[0]["c"][0][1],
        serde_json::json!(["haskell", "identifier"])
    );
    assert_eq!(para[0]["c"][1], "Data.Map.insert");
    assert_eq!(para[2]["t"], "Code");
    assert_eq!(para[2]["c"][0][1], serde_json::json!(["haskell", "module"]));
    assert_eq!(para[4]["t"], "Link");
    assert_eq!(para[4]["c"][2][0], "https://x.test/");
}

#[test]
fn reference_failures_are_errors_not_panics() {
    let table = read(&fixture("malformed-table.haddock")).unwrap_err();
    assert!(table.contains("Index too large"), "{table}");
    let code_point = read(&fixture("bad-code-point.haddock")).unwrap_err();
    assert!(code_point.contains("bad argument: 1114112"), "{code_point}");
    // Picture titles are literal text, so no reference is decoded there.
    assert!(read(b"<<p.png &#1114112;>>\n").is_ok());
    // A header cell clipped from the output is still evaluated.
    let clipped = b"+---+---+-----------+\n| h | i | &#1114112;|\n+===+===+===========+\n| a     | b         |\n+-------+-----------+\n";
    assert!(read(clipped).is_err());
}

#[test]
fn crlf_bom_tabs_and_latin1_input_are_normalized() {
    assert_eq!(
        read(b"\xef\xbb\xbf* a\r\n* b\r\n").unwrap(),
        read(b"* a\n* b\n").unwrap()
    );
    assert_eq!(read(b">\tx\n").unwrap(), read(b">   x\n").unwrap());
    let latin1 = read(b"caf\xe9\n").unwrap();
    assert_eq!(latin1["blocks"][0]["c"][0]["c"], "caf\u{e9}");
}

#[test]
fn tab_stop_and_preserve_tabs_match_pandoc_314() {
    let source = b">\t\tx\n";
    let expected = |code: &str| {
        serde_json::json!({
            "pandoc-api-version": [1, 23, 1, 2],
            "meta": {},
            "blocks": [{"t": "CodeBlock", "c": [["", [], []], code]}]
        })
    };
    assert_eq!(
        read_with(source, &tab_options(Some(2), false)).unwrap(),
        expected("  x")
    );
    assert_eq!(
        read_with(source, &tab_options(Some(8), false)).unwrap(),
        expected("              x")
    );
    assert_eq!(
        read_with(source, &tab_options(None, true)).unwrap(),
        expected("\t\tx")
    );
    assert!(
        read_with(source, &tab_options(Some(0), false))
            .unwrap_err()
            .contains("greater than zero")
    );
}

#[test]
fn deep_nesting_is_bounded_and_fails_cleanly() {
    let nested = |depth: usize| -> String {
        (0..depth)
            .map(|level| format!("{}* x\n\n", "    ".repeat(level)))
            .collect()
    };
    // Runs on the default 2 MiB test-thread stack. Checked on the document:
    // deep lists exceed serde_json's own recursion limit when re-parsing the
    // encoded JSON.
    let document = read_document(nested(129).as_bytes(), &FormatOptions::default());
    assert!(document.is_ok(), "{:?}", document.err());
    let error = read_document(nested(130).as_bytes(), &FormatOptions::default()).unwrap_err();
    assert!(error.contains("nested deeper"), "{error}");
}

#[test]
fn arbitrary_token_soup_never_panics() {
    const TOKENS: &[&str] = &[
        "a",
        "Foo",
        " ",
        "\n",
        "\n\n",
        "\n    ",
        "'",
        "`",
        "v'",
        "t'",
        "Data.Map",
        ".",
        "\"",
        "@",
        "/",
        "__",
        "<",
        ">",
        "<<",
        ">>",
        "[",
        "]",
        "(",
        ")",
        "!",
        "#",
        "&#65;",
        "&#9999999;",
        "\\",
        "http://x.test/p",
        "* ",
        "- ",
        "1. ",
        "(2) ",
        "> ",
        ">>> ",
        "prop> ",
        "= ",
        "== ",
        "@since 1.2",
        "+--+--+\n",
        "|a |b |\n",
        "|a|\n",
        "+==+==+\n",
        "\\(",
        "\\)",
        "\\[",
        "\\]",
        "\t",
        "中",
        "<BLANKLINE>",
        ":",
    ];
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..500 {
        let mut source = String::new();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        for _ in 0..(state % 40) {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            source.push_str(TOKENS[(state % TOKENS.len() as u64) as usize]);
        }
        let outcome = std::panic::catch_unwind(|| {
            read_document(source.as_bytes(), &FormatOptions::default())
        });
        assert!(outcome.is_ok(), "panicked on {source:?}");
    }
}
