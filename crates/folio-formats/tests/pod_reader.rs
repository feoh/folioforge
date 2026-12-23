use folio_core::model::{Document, MediaStore};
use folio_core::resource::ConversionContext;
use folio_formats::ResourceOptions;
use folio_formats::registry::{FormatOptions, FormatRegistry};
use std::path::PathBuf;

const FIXTURES: &str = "tests/compat/pod/reader";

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

fn read(source: &[u8], options: FormatOptions) -> Document {
    FormatRegistry::builtins()
        .reader("pod")
        .unwrap()
        .read(source, &options, &mut context())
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
fn pod_tab_options_match_pandoc_314() {
    let source = std::fs::read(format!("{FIXTURES}/tab-options.pod")).unwrap();
    for (options, expected_name) in [
        (
            FormatOptions::default(),
            "tab-options.default.expected.json",
        ),
        (
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
            "tab-options.stop-2.expected.json",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
            "tab-options.stop-8.expected.json",
        ),
        (
            FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            "tab-options.preserve.expected.json",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                preserve_tabs: false,
                ..FormatOptions::default()
            },
            "tab-options.preserve-false-stop-8.expected.json",
        ),
    ] {
        assert_eq!(
            without_media(read(&source, options)),
            expected(expected_name),
            "{expected_name}"
        );
    }
}

#[test]
fn pod_tab_normalization_handles_bom_crlf_and_unicode_columns() {
    let source = std::fs::read(format!("{FIXTURES}/tab-options.pod")).unwrap();
    let source = std::str::from_utf8(&source).unwrap().replace('\n', "\r\n");
    let source = format!("\u{feff}{source}");
    assert_eq!(
        without_media(read(
            source.as_bytes(),
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            }
        )),
        expected("tab-options.stop-8.expected.json")
    );
}

#[test]
fn pod_reader_rejects_invalid_tab_stops_and_bounds_expansion() {
    let source = std::fs::read(format!("{FIXTURES}/tab-options.pod")).unwrap();
    for (tab_stop, expected_message) in [
        (0, "tab stop must be greater than zero"),
        (usize::MAX, "expanded input exceeds the 128 MiB limit"),
    ] {
        let error = FormatRegistry::builtins()
            .reader("pod")
            .unwrap()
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
