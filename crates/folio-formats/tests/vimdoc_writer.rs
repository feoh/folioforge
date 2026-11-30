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
fn vimdoc_writer_defines_heading_tags_preserves_references_and_terminates_lines() {
    let document = folio_formats::json::decode(include_bytes!(
        "compat/vimdoc/writer/independent-probe.json"
    ))
    .expect("hand-authored Vimdoc AST fixture is valid");
    let mut context = new_context();
    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer("vimdoc")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    let text = String::from_utf8(output.main).unwrap();
    assert!(text.contains("*alpha-wide-界*"));
    assert!(text.contains("*second-heading*"));
    assert!(text.contains("#second-heading"));
    assert!(text.contains("wide 界"));
    assert!(text.contains(">\n    echo 'wide 界'\n<"));
    assert!(text.ends_with('\n'));
    assert!(!text.ends_with("\n\n"));
}

#[test]
fn vimdoc_writer_does_not_invent_a_tag_for_an_untagged_heading() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/vimdoc/writer/untagged-heading.json"))
            .unwrap();
    let mut context = new_context();
    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer("vimdoc")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    let title = "Unlabeled!";
    let expected = format!(
        "{}\n{}{}\n",
        "=".repeat(72),
        title,
        " ".repeat(74 - title.chars().count())
    );
    assert_eq!(output.main, expected.as_bytes());
}

#[test]
fn vimdoc_writer_omits_unsupported_raw_html_and_empty_document_is_one_newline() {
    let registry = FormatRegistry::builtins();
    let mut context = new_context();
    for (fixture, expected) in [("empty.json", "\n"), ("raw-html.json", "after raw\n")] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/compat/vimdoc/writer")
            .join(fixture);
        let bytes = std::fs::read(path).unwrap();
        let document = folio_formats::json::decode(&bytes).unwrap();
        let mut output = BufferedOutput::default();
        registry
            .writer("vimdoc")
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context,
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, expected.as_bytes());
    }
}
