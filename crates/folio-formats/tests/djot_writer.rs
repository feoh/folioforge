use folio_core::model::Document;
use folio_formats::registry::{BufferedOutput, Direction, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};

fn render(document: &Document) -> String {
    let registry = FormatRegistry::builtins();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    registry
        .writer("djot")
        .unwrap()
        .write(
            document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn djot_writer_handles_ordinary_document_probes_and_keeps_adjacent_spans() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/djot/writer/field-guide.json")).unwrap();
    let text = render(&document);
    assert!(text.contains(r"plot\{literal\}"), "{text:?}");
    assert!(text.contains("[A]{#first\n.note}[B]{#second}"), "{text:?}");
    assert!(text.contains("Next line\\\nHard line"), "{text:?}");
    assert!(
        text.contains("[watering\n  guide](https://example.org/garden-guide"),
        "{text:?}"
    );
    assert!(text.contains("\n  - Check soil"), "{text:?}");
    assert!(text.ends_with('\n'));
}

#[test]
fn djot_writer_empty_and_minimal_documents_are_stable() {
    let empty =
        folio_formats::json::decode(include_bytes!("compat/djot/writer/empty.json")).unwrap();
    assert_eq!(render(&empty), "\n");
    let minimal =
        folio_formats::json::decode(include_bytes!("compat/djot/writer/minimal.json")).unwrap();
    assert_eq!(render(&minimal), "Simple garden note.\n");
    assert!(FormatRegistry::builtins().writer("djot").is_ok());
    assert!(FormatRegistry::builtins().reader("djot").is_ok());
    assert!(
        FormatRegistry::builtins()
            .names(Direction::Output)
            .contains(&"djot")
    );
}

/// Only backticks at the start of a line can end a block of code, so others do
/// not make its fence longer. The expected text is Pandoc 3.14's.
#[test]
fn djot_writer_uses_minimal_fences_longer_than_embedded_backtick_runs() {
    let document = folio_formats::json::decode(
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"CodeBlock","c":[["",[],[]],"a````b"]},{"t":"CodeBlock","c":[["",[],[]],"````b"]},{"t":"Para","c":[{"t":"Code","c":[["",[],[]],"a````b"]}]}]}"#,
    )
    .unwrap();
    assert_eq!(
        render(&document),
        "```\na````b\n```\n\n`````\n````b\n`````\n\n`````a````b`````\n"
    );
}

#[test]
fn djot_citations_use_the_visible_text_fallback() {
    let doc =
        folio_formats::json::decode(include_bytes!("compat/djot/writer/citation.json")).unwrap();
    assert_eq!(render(&doc), "visible\n");
}
