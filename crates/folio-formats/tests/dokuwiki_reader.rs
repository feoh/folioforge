//! DokuWiki reader against pinned Pandoc 3.14 output
//! (`tests/compat/dokuwiki/reader/*.expected.json`).
use folio_core::model::{Block, Document};
use folio_formats::registry::{ExtensionOverride, FormatError, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::{Path, PathBuf};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/dokuwiki/reader");

fn read_with(source: &[u8], extensions: &[(&str, bool)]) -> Result<Document, FormatError> {
    let registry = FormatRegistry::builtins();
    let options = FormatOptions {
        extensions: extensions
            .iter()
            .map(|(name, enabled)| ExtensionOverride {
                name: (*name).to_owned(),
                enabled: *enabled,
            })
            .collect(),
        ..FormatOptions::default()
    };
    registry
        .validate_options(
            folio_formats::registry::Direction::Input,
            "dokuwiki",
            &options,
        )
        .unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from(FIXTURES),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    registry
        .reader("dokuwiki")
        .unwrap()
        .read(source, &options, &mut context)
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

fn assert_matches_reference(input: &str, expected: &str, extensions: &[(&str, bool)]) {
    let document = read_with(&fixture(input), extensions).unwrap();
    let reference = folio_formats::json::decode(&fixture(expected)).unwrap();
    assert_eq!(document, reference, "{input} with {extensions:?}");
}

#[test]
fn default_reader_matches_pinned_reference_for_every_probe() {
    for name in [
        "empty",
        "minimal",
        "namespace-links",
        "indented-lists",
        "table-cells",
        "nowiki",
        "link-adjacent-markup",
        "empty-list-item",
        "nested-document",
        "unterminated-markup",
        "garden-wiki",
        "smart-punctuation",
        "heading-identifiers",
        "east-asian-breaks",
        "raw-blocks",
    ] {
        assert_matches_reference(
            &format!("{name}.txt"),
            &format!("{name}.expected.json"),
            &[],
        );
    }
}

#[test]
fn extension_overrides_match_pinned_reference() {
    assert_matches_reference(
        "smart-punctuation.txt",
        "smart-punctuation.no-smart.expected.json",
        &[("smart", false)],
    );
    assert_matches_reference(
        "heading-identifiers.txt",
        "heading-identifiers.auto-identifiers.expected.json",
        &[("auto_identifiers", true)],
    );
    assert_matches_reference(
        "heading-identifiers.txt",
        "heading-identifiers.gfm-auto-identifiers.expected.json",
        &[("auto_identifiers", true), ("gfm_auto_identifiers", true)],
    );
    assert_matches_reference(
        "heading-identifiers.txt",
        "heading-identifiers.expected.json",
        &[("gfm_auto_identifiers", true)],
    );
    assert_matches_reference(
        "east-asian-breaks.txt",
        "east-asian-breaks.east-asian-line-breaks.expected.json",
        &[("east_asian_line_breaks", true)],
    );
    assert_matches_reference(
        "raw-blocks.txt",
        "raw-blocks.raw-html.expected.json",
        &[("raw_html", true)],
    );
}

#[test]
fn truncated_table_fails_like_the_reference_with_a_position() {
    let error = read_with(&fixture("truncated-table.txt"), &[]).unwrap_err();
    assert_eq!(error.format, "dokuwiki");
    assert!(error.message.starts_with("line 6, column 1:"), "{error}");
    assert!(error.message.contains("expecting inline"), "{error}");
}

#[test]
fn unsupported_reference_extensions_are_rejected_not_ignored() {
    let registry = FormatRegistry::builtins();
    for name in ["ascii_identifiers", "tex_math_dollars", "no_such_extension"] {
        let options = FormatOptions {
            extensions: vec![ExtensionOverride {
                name: name.to_owned(),
                enabled: true,
            }],
            ..FormatOptions::default()
        };
        assert!(
            registry
                .validate_options(
                    folio_formats::registry::Direction::Input,
                    "dokuwiki",
                    &options
                )
                .is_err(),
            "{name}"
        );
    }
}

#[test]
fn malformed_and_pathological_inputs_never_panic() {
    let deep_quote = format!("{} x\n", ">".repeat(400));
    let deep_list: String = (1..300)
        .map(|level| format!("{}* x\n", "  ".repeat(level)))
        .collect();
    let deep_inline = format!("{}x{}\n", "**//".repeat(300), "//**".repeat(300));
    let unmatched = "((".repeat(1000);
    let inputs: Vec<&[u8]> = vec![
        b"\xff\xfe not utf-8",
        b"| a\n| b |",
        b"| <code>x</code> |",
        b"<code>",
        b"[[",
        b"{{a.png?",
        b"&#99999999999999999999;",
        b"\r\n\r\n",
        b"\xef\xbb\xbf== h ==",
        deep_quote.as_bytes(),
        deep_list.as_bytes(),
        deep_inline.as_bytes(),
        unmatched.as_bytes(),
    ];
    for input in inputs {
        let outcome = std::panic::catch_unwind(|| read_with(input, &[]));
        assert!(outcome.is_ok(), "{:?}", String::from_utf8_lossy(input));
    }
    assert!(read_with(b"\xff", &[]).is_err());
    // Beyond the documented nesting bound the quote is read as literal text.
    assert!(matches!(
        &read_with(deep_quote.as_bytes(), &[]).unwrap().blocks[0],
        Block::Para(_)
    ));
}
