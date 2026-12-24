use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}
fn write(json: &[u8]) -> String {
    let document = folio_formats::json::decode(json).unwrap();
    let mut ctx = context();
    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer("org")
        .unwrap()
        .write(&document, &FormatOptions::default(), &mut ctx, &mut output)
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn org_writer_preserves_headlines_links_source_blocks_tables_and_notes() {
    let output = write(include_bytes!("compat/org/writer/independent-probe.json"));
    assert!(output.contains(
        "** Nested\n:PROPERTIES:\n:CUSTOM_ID: custom-id\n:CLASS: topic\n:owner: Ada\n:END:"
    ));
    assert!(output.contains("[[https://example.test][the link]]"));
    assert!(output.contains("[fn:1]"));
    assert!(output.ends_with("[fn:1] Footnote text\n"));
    assert!(output.contains("* TODO Task"));
    assert!(
        output.contains("#+begin_src python :session worker :results output\nprint(1)\n#+end_src")
    );
    assert!(output.contains("left|right"));
}

#[test]
fn org_writer_matches_pandoc_ordinary_document_oracle_and_drops_metadata() {
    let input = include_bytes!("compat/org/writer/ordinary-metadata.json");
    let output = write(input);
    let pandoc = include_str!("compat/org/writer/ordinary-metadata.org");

    assert_eq!(output, pandoc);
    assert!(output.contains("/careful/ *reading*"));
    assert!(output.contains("[[https://example.test/catalog][catalog]]"));
    assert!(!output.contains("Rae"));
    assert!(!output.contains("2031-04-05"));
    assert!(!output.contains("hydrology"));
}

#[test]
fn org_writer_keeps_a_roman_numeral_after_a_page_number() {
    let input = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Cite","c":[[{"citationId":"reed","citationPrefix":[],"citationSuffix":[{"t":"Str","c":", p. 3, iv"}],"citationMode":{"t":"NormalCitation"},"citationNoteNum":1,"citationHash":0}],[]]}]}]}"#;
    assert_eq!(write(input), "[cite:@reed p. 3, iv]\n");
}

#[test]
fn org_writer_handles_empty_minimal_and_intentionally_lossy_content() {
    assert_eq!(
        write(br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[]}"#),
        "\n"
    );
    assert_eq!(write(br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"hello"}]}]}"#), "hello\n");
    let raw = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"RawBlock","c":["html","<hr>"]},{"t":"Para","c":[{"t":"Str","c":"after"}]}]}"#;
    assert_eq!(
        write(raw),
        "#+begin_export html\n  <hr>\n#+end_export\n\nafter\n"
    );
}
