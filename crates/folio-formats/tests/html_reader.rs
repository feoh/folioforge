use folio_core::model::{Document, MediaStore};
use folio_core::resource::ConversionContext;
use folio_formats::ResourceOptions;
use folio_formats::registry::{FormatOptions, FormatRegistry};
use std::path::PathBuf;

const FIXTURES: &str = "tests/compat/html/reader";

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

fn read(options: FormatOptions) -> Document {
    read_fixture("tabs.html", options)
}

fn read_fixture(name: &str, options: FormatOptions) -> Document {
    let source = std::fs::read(format!("{FIXTURES}/{name}")).unwrap();
    FormatRegistry::builtins()
        .reader("html")
        .unwrap()
        .read(&source, &options, &mut context())
        .unwrap()
}

fn expected(name: &str) -> Document {
    folio_formats::json::decode(&std::fs::read(format!("{FIXTURES}/{name}")).unwrap()).unwrap()
}

fn without_media(mut document: Document) -> Document {
    document.media = MediaStore::default();
    document.media_references.clear();
    document
}

#[test]
fn html_tab_options_match_pandoc_314_at_default_and_custom_widths() {
    for (options, expected_name) in [
        (FormatOptions::default(), "tabs-default.expected.json"),
        (
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
            "tabs-stop-2.expected.json",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
            "tabs-stop-8.expected.json",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                preserve_tabs: false,
                ..FormatOptions::default()
            },
            "tabs-preserve-false-stop-8.expected.json",
        ),
        (
            FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            "tabs-preserve.expected.json",
        ),
    ] {
        assert_eq!(
            without_media(read(options)),
            expected(expected_name),
            "{expected_name}"
        );
    }
}

#[test]
fn html_tab_options_handle_unicode_crlf_and_bom_boundaries() {
    for (options, expected_name) in [
        (
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
            "tab-boundaries.stop-2.expected.json",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
            "tab-boundaries.stop-8.expected.json",
        ),
        (
            FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            "tab-boundaries.preserve.expected.json",
        ),
    ] {
        assert_eq!(
            without_media(read_fixture("tab-boundaries.html", options)),
            expected(expected_name),
            "{expected_name}"
        );
    }
}

#[test]
fn html_reader_rejects_invalid_tab_stops_and_bounds_expansion() {
    let source = std::fs::read(format!("{FIXTURES}/tabs.html")).unwrap();
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("html").unwrap();
    for (tab_stop, expected_message) in [
        (0, "tab stop must be greater than zero"),
        (
            usize::MAX,
            "normalized input exceeds the 134217728 byte limit",
        ),
    ] {
        let error = reader
            .read(
                &source,
                &FormatOptions {
                    tab_stop: Some(tab_stop),
                    ..FormatOptions::default()
                },
                &mut context(),
            )
            .unwrap_err();
        assert!(
            error.message.contains(expected_message),
            "{tab_stop}: {error}"
        );
    }
}

#[test]
fn hostile_html_is_bounded() {
    let read_source = |source: &str| {
        FormatRegistry::builtins().reader("html").unwrap().read(
            source.as_bytes(),
            &FormatOptions::default(),
            &mut context(),
        )
    };
    for rejected in [
        "<div>".repeat(100_000),
        format!(
            "<p>{}</p><section role=doc-endnotes><li id=k>{}</li></section>",
            "<a role=doc-noteref href='#k'>1</a>".repeat(5_000),
            "y ".repeat(2_000)
        ),
    ] {
        assert!(read_source(&rejected).is_err());
    }
    // Elements without an end must not be tried again for every ancestor.
    for accepted in [
        format!("{}x</div>", "<b>".repeat(400)),
        "<table><tr><td>".repeat(150),
        "<ul><li>".repeat(200),
        format!("{}x", "<a>".repeat(50_000)),
        "<table><tr><td colspan=99999999 rowspan=99999999>x</td></tr></table>".to_owned(),
        "<".repeat(100_000),
    ] {
        assert!(read_source(&accepted).is_ok());
    }
}
