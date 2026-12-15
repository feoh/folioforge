use folio_core::model::{Block, Inline, Target};
use folio_formats::registry::{Direction, ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions, creole};

macro_rules! fixture {
    ($name:literal) => {
        (
            include_str!(concat!("compat/creole/reader/", $name, ".creole")),
            include_bytes!(concat!("compat/creole/reader/", $name, ".expected.json")).as_slice(),
        )
    };
}

fn expected(json: &[u8]) -> folio_core::model::Document {
    folio_formats::json::decode(json).expect("pinned reference JSON decodes")
}

fn read_through_registry(source: &str, options: &FormatOptions) -> folio_core::model::Document {
    let registry = FormatRegistry::builtins();
    registry
        .validate_options(Direction::Input, "creole", options)
        .expect("creole accepts its reference extensions");
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    registry
        .reader("creole")
        .unwrap()
        .read(source.as_bytes(), options, &mut context)
        .unwrap()
}

#[test]
fn every_pinned_probe_matches_the_reference_document() {
    for (name, (source, json)) in [
        ("empty", fixture!("empty")),
        ("minimal", fixture!("minimal")),
        ("italics", fixture!("italics")),
        ("links", fixture!("links")),
        ("escapes", fixture!("escapes")),
        ("nested", fixture!("nested")),
        ("empty-item-absorbed", fixture!("empty-item-absorbed")),
        ("ordinary", fixture!("ordinary")),
        ("east-asian", fixture!("east-asian")),
    ] {
        assert_eq!(creole::read(source).unwrap(), expected(json), "{name}");
    }
}

#[test]
fn tab_stop_and_preserve_tabs_match_pandoc_3_14() {
    let source = "{{{\na\tb\n}}}\n";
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
        let document = read_through_registry(source, &options);
        assert!(
            matches!(document.blocks.as_slice(), [Block::CodeBlock(_, actual)] if actual == code)
        );
    }
}

#[test]
fn link_targets_stay_separate_from_visible_labels() {
    let document = creole::read("[[Two Words|label]] http://a.com/{x}\n").unwrap();
    let [Block::Para(inlines)] = document.blocks.as_slice() else {
        panic!("expected one paragraph: {:?}", document.blocks);
    };
    let links: Vec<(&[Inline], &Target)> = inlines
        .iter()
        .filter_map(|inline| match inline {
            Inline::Link(_, label, target) => Some((label.as_slice(), target)),
            _ => None,
        })
        .collect();
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].0, [Inline::Str("label".into())]);
    assert_eq!(links[0].1.url, "Two Words");
    assert_eq!(links[1].0, [Inline::Str("http://a.com/{x}".into())]);
    assert_eq!(links[1].1.url, "http://a.com/%7Bx%7D");
}

#[test]
fn unterminated_inline_nowiki_is_a_positioned_error() {
    let source = include_str!("compat/creole/reader/unterminated-nowiki.creole");
    let error = creole::read(source).unwrap_err().to_string();
    assert!(error.contains("Error at (line 1, column 18)"), "{error}");
    assert!(error.contains("unexpected '\\n'"), "{error}");
}

#[test]
fn a_list_item_without_content_is_a_positioned_error() {
    let source = include_str!("compat/creole/reader/empty-item-error.creole");
    let error = creole::read(source).unwrap_err().to_string();
    assert!(error.contains("Error at (line 3, column 2)"), "{error}");
    assert!(error.contains("unexpected ()"), "{error}");
}

#[test]
fn east_asian_line_breaks_on_and_off_match_the_reference() {
    let source = include_str!("compat/creole/reader/east-asian.creole");
    for (enabled, json) in [
        (
            false,
            include_bytes!("compat/creole/reader/east-asian.expected.json").as_slice(),
        ),
        (
            true,
            include_bytes!("compat/creole/reader/east-asian-extension-on.expected.json").as_slice(),
        ),
    ] {
        let options = FormatOptions {
            extensions: vec![ExtensionOverride {
                name: "east_asian_line_breaks".into(),
                enabled,
            }],
            ..FormatOptions::default()
        };
        assert_eq!(read_through_registry(source, &options), expected(json));
    }
}

#[test]
fn unknown_extensions_are_rejected() {
    let options = FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "smart".into(),
            enabled: true,
        }],
        ..FormatOptions::default()
    };
    assert!(
        FormatRegistry::builtins()
            .validate_options(Direction::Input, "creole", &options)
            .is_err()
    );
}

#[test]
fn deeply_nested_markup_fails_cleanly_instead_of_overflowing() {
    let source = "**a //b ".repeat(400);
    let error = creole::read(&source).unwrap_err().to_string();
    assert!(error.contains("nested too deeply"), "{error}");
    let lists: String = (1..=200)
        .map(|level| format!("{} x\n", "*".repeat(level)))
        .collect();
    let error = creole::read(&lists).unwrap_err().to_string();
    assert!(error.contains("nested too deeply"), "{error}");
}

#[test]
fn malformed_inputs_never_panic() {
    for source in [
        "{{{", "{{", "[[", "[[x|{{", "<<<", "~", "|", "|=", "=", "*", "#\n", "**//", "\\\\",
        "{{{\n", "{{{\nx\n", "----", "http:", "~http:", "* a\n**", "|a|\n|=",
    ] {
        let _ = creole::read(source);
    }
}
