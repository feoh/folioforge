use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;

fn read_with(source: &str, extensions: &[(&str, bool)]) -> Result<Value, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry
        .reader("mediawiki")
        .map_err(|error| error.to_string())?;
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
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .map_err(|error| error.to_string())?;
    let document = reader
        .read(source.as_bytes(), &options, &mut context)
        .map_err(|error| error.to_string())?;
    assert!(
        document.media.is_empty() && document.media_references.is_empty(),
        "MediaWiki images are references only; no media is embedded"
    );
    serde_json::from_slice(&folio_formats::json::encode(&document).unwrap())
        .map_err(|error| error.to_string())
}

fn read(source: &str) -> Result<Value, String> {
    read_with(source, &[])
}

macro_rules! fixture {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("compat/mediawiki/reader/", $name, ".mediawiki")),
            include_str!(concat!("compat/mediawiki/reader/", $name, ".expected.json")),
        )
    };
}

#[test]
fn matches_pinned_pandoc_314_reader_snapshots() {
    for (name, source, expected) in [
        fixture!("mixed-lists"),
        fixture!("piped-links"),
        fixture!("templates"),
        fixture!("wikitable-rows"),
        fixture!("nested"),
        fixture!("headings"),
        fixture!("ordinary"),
        fixture!("minimal"),
        fixture!("empty"),
        fixture!("unclosed-markup"),
    ] {
        let actual = read(source).unwrap_or_else(|error| panic!("{name}: {error}"));
        let expected: Value = serde_json::from_str(expected).unwrap();
        assert_eq!(actual, expected, "{name} differs from Pandoc 3.14");
    }
}

#[test]
fn identifier_extensions_match_pinned_on_and_off_snapshots() {
    let source = include_str!("compat/mediawiki/reader/headings.mediawiki");
    for (extensions, expected) in [
        (
            &[("auto_identifiers", false)][..],
            include_str!("compat/mediawiki/reader/headings-no-identifiers.expected.json"),
        ),
        (
            &[("gfm_auto_identifiers", true)][..],
            include_str!("compat/mediawiki/reader/headings-gfm-identifiers.expected.json"),
        ),
        (
            &[("auto_identifiers", true)][..],
            include_str!("compat/mediawiki/reader/headings.expected.json"),
        ),
    ] {
        let actual = read_with(source, extensions).unwrap();
        let expected: Value = serde_json::from_str(expected).unwrap();
        assert_eq!(actual, expected, "{extensions:?}");
    }
}

#[test]
fn unsupported_extensions_are_rejected_rather_than_ignored() {
    let error = read_with("text", &[("raw_html", true)]).unwrap_err();
    assert!(error.contains("raw_html"), "{error}");
}

#[test]
fn behavior_switches_become_boolean_metadata() {
    let document = read("__NOTOC__ text __NOEDITSECTION__\n").unwrap();
    assert_eq!(document["meta"]["notoc"]["c"], Value::Bool(true));
    assert_eq!(document["meta"]["noeditsection"]["c"], Value::Bool(true));
    assert_eq!(document["blocks"][0]["c"][0]["c"], "text");
}

#[test]
fn link_targets_are_escaped_separately_from_visible_labels() {
    let document = read("[[Main  Page|the ''front'' page]]s").unwrap();
    let link = &document["blocks"][0]["c"][0];
    assert_eq!(link["t"], "Link");
    assert_eq!(link["c"][2][0], "Main_Page");
    assert_eq!(link["c"][2][1], "the front page");
    assert_eq!(link["c"][1][2]["t"], "Emph");
    assert_eq!(link["c"][1][4]["c"], "pages");
}

#[test]
fn truncated_and_stray_markup_matches_reference_errors_without_panicking() {
    let truncated = include_str!("compat/mediawiki/reader/truncated-table.mediawiki");
    let error = read(truncated).unwrap_err();
    assert!(error.contains("unexpected end of input"), "{error}");
    let error = read("a </ref> b").unwrap_err();
    assert!(error.contains("TagClose \"ref\""), "{error}");
    for source in [
        "{|",
        "{|\n |}",
        "<pre>",
        "<blockquote>",
        "[[",
        "'''''",
        "{{{{",
        "<ref>",
        "* ;: #",
        "{|\n| a=\"1\n|}",
        "\u{feff}\t\r\n",
    ] {
        let result = std::panic::catch_unwind(|| read(source));
        assert!(result.is_ok(), "reader panicked on {source:?}");
    }
}

#[test]
fn unclosed_nesting_is_parsed_in_polynomial_time() {
    // Pandoc 3.14 does not finish these inputs; the native reader memoizes
    // failed rule attempts instead of backtracking exponentially.
    for source in [
        "{{a|".repeat(300),
        "[[a|".repeat(300),
        "<sup>".repeat(300),
        "''[[a|<sup>{{b|".repeat(60),
    ] {
        assert!(read(&source).is_ok());
    }
}

#[test]
fn deeply_nested_wikitables_hit_the_work_budget_instead_of_hanging() {
    // Like Pandoc, a table nested in a cell is parsed twice per level; a
    // shallow nesting still parses, a deep one fails with a clear error.
    let shallow = format!("{}x\n{}", "{|\n|\n".repeat(4), "|}\n".repeat(4));
    assert!(read(&shallow).is_ok());
    let deep = format!("{}x\n{}", "{|\n|\n".repeat(40), "|}\n".repeat(40));
    let error = read(&deep).unwrap_err();
    assert!(error.contains("too complex"), "{error}");
}

#[test]
fn hostile_nesting_depth_fails_cleanly_instead_of_overflowing() {
    let source = format!("{}x{}", "''".repeat(200), "''".repeat(200));
    assert!(read(&source).is_ok());
    let source = format!("{} item\n", "*".repeat(300));
    assert!(read(&source).is_ok());
    for (open, close) in [
        ("a<ref>", "</ref>"),
        ("<sup>", "</sup>"),
        ("<blockquote>", "</blockquote>"),
        ("[[a|", "]]"),
        ("<ul><li>", "</li></ul>"),
    ] {
        let source = format!("{}x{}", open.repeat(2000), close.repeat(2000));
        let error = read(&source).unwrap_err();
        assert!(error.contains("nested more than"), "{open}: {error}");
    }
}
