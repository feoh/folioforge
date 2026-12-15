//! Vimwiki reader probes pinned to Pandoc 3.14 output.
//!
//! Every `tests/compat/vimwiki/reader/*.expected.json` file is the exact
//! `pandoc -f <format> -t json` output for the adjacent `.wiki` source; see
//! that directory's README for provenance and the format/extension used.

use folio_core::model::{Block, Document, Inline, MetaValue};
use folio_formats::registry::{Direction, ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::vimwiki::{self, VimwikiOptions};
use folio_formats::{ConversionContext, ResourceOptions};

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/tests/compat/vimwiki/reader/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn expected(name: &str) -> Document {
    folio_formats::json::decode(fixture(&format!("{name}.expected.json")).as_bytes()).unwrap()
}

fn assert_matches_reference(name: &str, options: VimwikiOptions) {
    let document = vimwiki::read_with_options(&fixture(&format!("{name}.wiki")), options).unwrap();
    assert_eq!(document, expected(name), "{name} differs from Pandoc 3.14");
}

fn read_through_registry(source: &[u8], extensions: &[(&str, bool)]) -> Result<Document, String> {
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
        .validate_options(Direction::Input, "vimwiki", &options)
        .map_err(|error| error.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .map_err(|error| error.to_string())?;
    registry
        .reader("vimwiki")
        .map_err(|error| error.to_string())?
        .read(source, &options, &mut context)
        .map_err(|error| error.to_string())
}

#[test]
fn default_probes_match_pinned_reference_output() {
    for name in [
        "ordinary",
        "heading-ids",
        "local-links",
        "task-lists",
        "preformatted",
        "nested",
        "literal-adjacent",
        "empty-list-item",
        "minimal",
        "empty",
        "malformed",
        "identifier-extensions",
        "media-math-markers",
    ] {
        assert_matches_reference(name, VimwikiOptions::default());
    }
}

#[test]
fn tab_stop_and_preserve_tabs_match_pandoc_3_14() {
    let source = "{{{\na\tb\n}}}\n";
    for (tab_stop, preserve_tabs, expected) in [
        (2, false, "a b"),
        (8, false, "a       b"),
        (4, true, "a\tb"),
    ] {
        let options = VimwikiOptions {
            tab_stop,
            preserve_tabs,
            ..VimwikiOptions::default()
        };
        let document = vimwiki::read_with_options(source, options).unwrap();
        assert!(
            matches!(document.blocks.as_slice(), [Block::CodeBlock(_, actual)] if actual == expected)
        );
    }
    let options = VimwikiOptions {
        tab_stop: 0,
        ..VimwikiOptions::default()
    };
    assert!(
        vimwiki::read_with_options(source, options)
            .unwrap_err()
            .contains("greater than zero")
    );
}

#[test]
fn auto_identifiers_off_leaves_empty_headings_without_identifiers() {
    let off = VimwikiOptions {
        auto_identifiers: false,
        ..VimwikiOptions::default()
    };
    assert_matches_reference("empty-heading", off);
    let on = vimwiki::read(&fixture("empty-heading.wiki")).unwrap();
    let identifiers: Vec<&str> = on
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Header(_, attr, _) => Some(attr.identifier.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(identifiers, ["section", "Named", "section-1"]);
}

#[test]
fn east_asian_line_breaks_drops_soft_breaks_between_wide_characters() {
    let on = VimwikiOptions {
        east_asian_line_breaks: true,
        ..VimwikiOptions::default()
    };
    assert_matches_reference("east-asian", on);
    let off = vimwiki::read(&fixture("east-asian.wiki")).unwrap();
    let Block::Para(inlines) = &off.blocks[0] else {
        panic!("expected a paragraph");
    };
    assert_eq!(inlines[1], Inline::SoftBreak);
}

#[test]
fn registry_applies_ordered_extension_overrides() {
    let source = fixture("empty-heading.wiki");
    let document = read_through_registry(
        source.as_bytes(),
        &[("auto_identifiers", false), ("auto_identifiers", true)],
    )
    .unwrap();
    assert_eq!(document, vimwiki::read(&source).unwrap());
    let document =
        read_through_registry(source.as_bytes(), &[("auto_identifiers", false)]).unwrap();
    assert_eq!(document, expected("empty-heading"));
    for accepted in [
        "ascii_identifiers",
        "gfm_auto_identifiers",
        "east_asian_line_breaks",
    ] {
        read_through_registry(b"x\n", &[(accepted, true)]).unwrap();
    }
    let error = read_through_registry(b"x\n", &[("smart", true)]).unwrap_err();
    assert!(error.contains("unknown extension"), "{error}");
}

#[test]
fn identifier_style_extensions_are_accepted_without_changing_output() {
    // Pandoc 3.14 produces byte-identical JSON for every combination of
    // `ascii_identifiers` and `gfm_auto_identifiers` on this fixture: header
    // identifiers are the stringified text, and only empty text is generated.
    let source = fixture("identifier-extensions.wiki");
    let reference = expected("identifier-extensions");
    for extensions in [
        &[][..],
        &[("ascii_identifiers", true)][..],
        &[("gfm_auto_identifiers", true)][..],
        &[("gfm_auto_identifiers", true), ("ascii_identifiers", true)][..],
    ] {
        let document = read_through_registry(source.as_bytes(), extensions).unwrap();
        assert_eq!(document, reference, "{extensions:?}");
    }
}

#[test]
fn input_normalization_matches_pandoc_text_sources() {
    let crlf = vimwiki::read("\u{feff}= Title =\r\nline one\r\nline\ttwo").unwrap();
    let lf = vimwiki::read("= Title =\nline one\nline two\n").unwrap();
    assert_eq!(crlf, lf);
    let latin1 = read_through_registry(b"caf\xe9\n", &[]).unwrap();
    assert_eq!(
        latin1.blocks,
        [Block::Para(vec![Inline::Str("caf\u{e9}".into())])]
    );
}

#[test]
fn first_metadata_placeholder_wins() {
    let document = vimwiki::read("%title First\n%title Second\n%date 2024\n").unwrap();
    assert_eq!(
        document.metadata.get("title"),
        Some(&MetaValue::Inlines(vec![Inline::Str("First".into())]))
    );
    assert!(document.blocks.is_empty());
}

#[test]
fn long_flat_lists_do_not_grow_the_native_stack() {
    let source: String = (0..5000).map(|index| format!("* item {index}\n")).collect();
    let document = vimwiki::read(&source).unwrap();
    let [Block::BulletList(items)] = document.blocks.as_slice() else {
        panic!("expected one bullet list");
    };
    assert_eq!(items.len(), 5000);
}

#[test]
fn pathological_nesting_is_rejected_without_panicking() {
    let depth = 3000;
    let source = format!("{}x{}\n", "[[a|".repeat(depth), "]]".repeat(depth));
    let error = vimwiki::read(&source).unwrap_err();
    assert!(error.contains("nesting"), "{error}");
}

#[test]
fn truncated_fixture_prefixes_never_panic() {
    for name in [
        "ordinary",
        "nested",
        "malformed",
        "preformatted",
        "local-links",
    ] {
        let source = fixture(&format!("{name}.wiki"));
        let mut end = 0;
        while end <= source.len() {
            if source.is_char_boundary(end) {
                vimwiki::read(&source[..end]).unwrap();
            }
            end += 7;
        }
    }
}
