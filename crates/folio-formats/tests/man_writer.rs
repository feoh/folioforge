use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

fn new_context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

#[test]
fn man_writer_formats_content_and_escapes_request_injection() {
    let fixture = include_bytes!("fixtures/pandoc-3.14-man-basic.json");
    let document = folio_formats::json::decode(fixture).unwrap();
    let registry = FormatRegistry::builtins();
    let mut context = new_context();
    let mut output = BufferedOutput::default();
    registry
        .writer("man")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    let text = String::from_utf8(output.main).unwrap();
    assert!(text.starts_with(".SH NAME\n"));
    assert!(text.contains("\\f[I]example\\f[R]"));
    assert!(text.contains(".IP \\(bu 2\n"));
    assert!(text.contains("\\f[CR]second\\f[R]"));
    assert!(text.contains(".EX\n\\&.unsafe\n.EE\n"));
}

#[test]
fn man_writer_ignores_unrendered_metadata_notes() {
    let document = folio_formats::json::decode(include_bytes!(
        "compat/sweep/man-writer-sweep-7ceacd2a.json"
    ))
    .unwrap();
    let registry = FormatRegistry::builtins();
    let mut context = new_context();
    let mut output = BufferedOutput::default();
    registry
        .writer("man")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    assert_eq!(output.main, b"\n");
}

#[test]
fn man_writer_preserves_spaces_around_ignored_header_raw() {
    let document = folio_formats::json::decode(
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{"header-includes":{"t":"MetaInlines","c":[{"t":"Str","c":"raw"},{"t":"Space"},{"t":"RawInline","c":["html","x"]},{"t":"Space"},{"t":"Str","c":"line"}]}},"blocks":[{"t":"Para","c":[{"t":"Str","c":"x"}]}]}"#,
    )
    .unwrap();
    let registry = FormatRegistry::builtins();
    let mut context = new_context();
    let mut output = BufferedOutput::default();
    registry
        .writer("man")
        .unwrap()
        .write(
            &document,
            &FormatOptions {
                standalone: true,
                ..FormatOptions::default()
            },
            &mut context,
            &mut output,
        )
        .unwrap();
    let text = String::from_utf8(output.main).unwrap();
    assert!(text.contains("raw  line"));
}

#[test]
fn man_writer_omits_percent_decoded_bare_link_text() {
    let document = folio_formats::json::decode(include_bytes!(
        "compat/sweep/man-writer-sweep-0622d609.json"
    ))
    .unwrap();
    let registry = FormatRegistry::builtins();
    let mut context = new_context();
    let mut output = BufferedOutput::default();
    registry
        .writer("man")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    let text = String::from_utf8(output.main).unwrap();
    assert!(text.contains(".UR http://example.org/%7Bid%7D%7Craw\n.UE \\c"));
    assert!(!text.contains("http://example.org/{id}|raw"));
}

#[test]
fn man_writer_keeps_citation_uri_links_as_text() {
    let document = folio_formats::json::decode(
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Link","c":[["",[],[]],[{"t":"Str","c":"cite:c"}],["cite:c",""]]}]}]}"#,
    )
    .unwrap();
    let registry = FormatRegistry::builtins();
    let mut context = new_context();
    let mut output = BufferedOutput::default();
    registry
        .writer("man")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    assert_eq!(output.main, b".PP\ncite:c\n");
}

#[test]
fn man_writer_uses_bare_backslash_for_trailing_link_space() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/djot/writer/autolink-classes.json"))
            .unwrap();
    let registry = FormatRegistry::builtins();
    let mut context = new_context();
    let mut output = BufferedOutput::default();
    registry
        .writer("man")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    let text = String::from_utf8(output.main).unwrap();
    assert!(text.ends_with(".ME \\c\n\\\n"));
}

#[test]
fn man_writer_omits_zero_width_table_specs() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/xml/writer/zero-column-widths.json"))
            .unwrap();
    let registry = FormatRegistry::builtins();
    let mut context = new_context();
    let mut output = BufferedOutput::default();
    registry
        .writer("man")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    let text = String::from_utf8(output.main).unwrap();
    assert!(text.contains("tab(@);\nl.\n"));
    assert!(text.contains("tab(@);\nl l.\n"));
    assert!(text.contains("tab(@);\nlw(0.0n) lw(35.0n).\n"));
}

#[test]
fn man_writer_uses_the_bundled_standalone_template() {
    let fixture = include_bytes!("compat/man/writer/field-notes.json");
    let document = folio_formats::json::decode(fixture).unwrap();
    let registry = FormatRegistry::builtins();
    let mut context = new_context();
    let mut output = BufferedOutput::default();
    registry
        .writer("man")
        .unwrap()
        .write(
            &document,
            &FormatOptions {
                standalone: true,
                ..FormatOptions::default()
            },
            &mut context,
            &mut output,
        )
        .unwrap();
    let text = String::from_utf8(output.main).unwrap();
    assert!(text.starts_with(".TH \""));
    assert!(text.contains(".TH \"Folioforge\" \"1\" \"2024\" \"Folioforge Manual\"\n"));
    assert!(text.ends_with(".SH AUTHORS\nAda Lovelace; Lin.\n"));
}

#[test]
fn man_writer_emits_a_newline_for_empty_documents() {
    let registry = FormatRegistry::builtins();
    let mut context = new_context();
    let mut output = BufferedOutput::default();
    registry
        .writer("man")
        .unwrap()
        .write(
            &folio_core::model::Document::empty(),
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    assert_eq!(output.main, b"\n");
}
