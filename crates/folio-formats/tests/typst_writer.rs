use folio_core::model::Document;
use folio_formats::registry::{BufferedOutput, FormatOptions, Writer};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

fn render(document: &Document) -> String {
    render_with_options(document, &FormatOptions::default()).unwrap()
}

fn render_with_options(document: &Document, options: &FormatOptions) -> Result<String, String> {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    folio_formats::typst::TypstWriter
        .write(document, options, &mut context, &mut output)
        .map_err(|error| error.to_string())?;
    String::from_utf8(output.main).map_err(|error| error.to_string())
}

#[test]
fn typst_writer_handles_empty_and_minimal_documents() {
    assert_eq!(render(&Document::empty()), "\n");
    let document = folio_formats::json::decode(
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"hello"}]}]}"#,
    )
    .unwrap();
    assert_eq!(render(&document), "hello\n");
}

#[test]
fn typst_writer_rejects_unimplemented_standalone_output() {
    let options = FormatOptions {
        standalone: true,
        ..FormatOptions::default()
    };
    let error = render_with_options(&Document::empty(), &options).unwrap_err();
    assert!(error.contains("standalone output is unsupported"));
}

#[test]
fn typst_writer_emits_ordinary_document_constructs() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/typst/writer/ordinary-probe.json"))
            .unwrap();
    let output = render(&document);
    assert_eq!(
        output,
        include_str!("compat/typst/writer/ordinary-probe.expected.typ")
    );
}

#[test]
fn typst_writer_matches_the_pinned_link_only_oracle() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/typst/writer/safe-ordinary.json"))
            .unwrap();
    assert_eq!(
        render(&document),
        include_str!("compat/typst/writer/safe-ordinary.expected.typ")
    );
}

#[test]
fn typst_writer_matches_pinned_heading_and_code_oracles() {
    let cases = [
        (
            include_bytes!("compat/typst/writer/heading-only.json").as_slice(),
            include_str!("compat/typst/writer/heading-only.expected.typ"),
        ),
        (
            include_bytes!("compat/typst/writer/code-only.json").as_slice(),
            include_str!("compat/typst/writer/code-only.expected.typ"),
        ),
    ];
    for (json, expected) in cases {
        let document = folio_formats::json::decode(json).unwrap();
        assert_eq!(render(&document), expected);
    }
}

#[test]
fn typst_writer_matches_pinned_required_constructor_probe() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/typst/writer/independent-probe.json"))
            .unwrap();
    assert_eq!(
        render(&document),
        include_str!("compat/typst/writer/independent-probe.expected.typ")
    );
}

#[test]
fn typst_writer_matches_pinned_ordered_list_styles_and_delimiters() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/typst/writer/list-attributes.json"))
            .unwrap();
    assert_eq!(
        render(&document),
        include_str!("compat/typst/writer/list-attributes.expected.typ")
    );
}

#[test]
fn typst_writer_emits_block_rich_list_items_without_dropping_blocks() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/typst/writer/block-rich-lists.json"))
            .unwrap();
    assert_eq!(
        render(&document),
        include_str!("compat/typst/writer/block-rich-lists.folioforge.expected.typ")
    );
}

#[test]
fn typst_writer_matches_pinned_blockquote_line_block_definition_list_and_rule() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/typst/writer/block-layouts.json"))
            .unwrap();
    assert_eq!(
        render(&document),
        include_str!("compat/typst/writer/block-layouts.expected.typ")
    );
}

#[test]
fn typst_writer_preserves_ordering_attributes_for_block_rich_items() {
    let document = folio_formats::json::decode(
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"OrderedList","c":[[4,{"t":"LowerAlpha"},{"t":"OneParen"}],[[{"t":"Para","c":[{"t":"Str","c":"First paragraph"}]},{"t":"CodeBlock","c":[["",[],[]],"code"]}]]]}]}"#,
    )
    .unwrap();
    let output = render(&document);
    assert!(output.contains("#enum(start: 4, numbering: \"a)\",\n"));
    assert!(output.contains("First paragraph"));
    assert!(output.contains("code"));
}

#[test]
fn typst_writer_matches_pinned_table_sections_and_footer() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/typst/writer/table-sections.json"))
            .unwrap();
    assert_eq!(
        render(&document),
        include_str!("compat/typst/writer/table-sections.expected.typ")
    );
}

#[test]
fn typst_writer_matches_pinned_relative_column_widths() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/typst/writer/table-widths.json"))
            .unwrap();
    assert_eq!(
        render(&document),
        include_str!("compat/typst/writer/table-widths.expected.typ")
    );
}

#[test]
fn typst_writer_rejects_unrepresentable_relative_widths() {
    let json =
        include_str!("compat/typst/writer/table-widths.json").replace("\"c\":0.25", "\"c\":0.255");
    assert_ne!(json, include_str!("compat/typst/writer/table-widths.json"));
    let document = folio_formats::json::decode(json.as_bytes()).unwrap();
    let error = render_with_options(&document, &FormatOptions::default()).unwrap_err();
    assert!(error.contains("table shape requires unsupported"));
}

#[test]
fn typst_writer_matches_pinned_horizontal_column_span_output() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/typst/writer/table-colspan.json"))
            .unwrap();
    assert_eq!(
        render(&document),
        include_str!("compat/typst/writer/table-colspan.expected.typ")
    );
}

#[test]
fn typst_writer_rejects_unimplemented_row_spans() {
    let json = include_str!("compat/typst/writer/table-sections.json").replace(
        "{\"t\":\"AlignDefault\"},1,1,[{\"t\":\"Plain\",\"c\":[{\"t\":\"Str\",\"c\":\"Key\"}]}]]",
        "{\"t\":\"AlignDefault\"},2,1,[{\"t\":\"Plain\",\"c\":[{\"t\":\"Str\",\"c\":\"Key\"}]}]]",
    );
    assert_ne!(
        json,
        include_str!("compat/typst/writer/table-sections.json")
    );
    let document = folio_formats::json::decode(json.as_bytes()).unwrap();
    let error = render_with_options(&document, &FormatOptions::default()).unwrap_err();
    assert!(error.contains("table shape requires unsupported"));
}

#[test]
fn typst_writer_matches_pinned_figure_caption_and_display_math_oracles() {
    for (input, expected) in [
        (
            include_bytes!("compat/typst/writer/figure-caption.json").as_slice(),
            include_str!("compat/typst/writer/figure-caption.expected.typ"),
        ),
        (
            include_bytes!("compat/typst/writer/math-display.json").as_slice(),
            include_str!("compat/typst/writer/math-display.expected.typ"),
        ),
    ] {
        let document = folio_formats::json::decode(input).unwrap();
        assert_eq!(render(&document), expected);
    }
}

#[test]
fn typst_writer_escapes_text_and_string_boundaries() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/typst/writer/escaping-probe.json"))
            .unwrap();
    let output = render(&document);
    assert!(output.contains("\\# \\$ \\* \\_ \\[ \\] "), "{output:?}");
    assert!(output.contains("\\\\"), "{output:?}");
    assert_eq!(
        output,
        "\\# \\$ \\* \\_ \\[ \\] \\\\ `quote \" and slash \\`\n"
    );
}

#[test]
fn typst_writer_omits_untrusted_source_and_never_reads_resources() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/typst/writer/security-probe.json"))
            .unwrap();
    let output = render(&document);
    assert!(output.contains("#text[alt]"));
    assert!(!output.contains("#image"));
    assert!(!output.contains("#include"));
    // Pandoc 3.14 emits image(...) and #include(...) for this same AST. Those
    // executable/resource-reading constructs are deliberately dropped here.
}

#[test]
fn typst_writer_chooses_code_fences_longer_than_embedded_backtick_runs() {
    let document = folio_formats::json::decode(
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"CodeBlock","c":[["",[],[]],"a````b"]},{"t":"Para","c":[{"t":"Code","c":[["",[],[]],"a````b"]}]}]}"#,
    )
    .unwrap();
    assert_eq!(
        render(&document),
        "`````\na````b\n`````\n\n`````a````b`````\n"
    );
}

#[test]
fn typst_writer_does_not_leave_gaps_for_omitted_raw_blocks() {
    let document = folio_formats::json::decode(
        br##"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"RawBlock","c":["typst","#include(\\\"/tmp/ignored\\\")"]},{"t":"Para","c":[{"t":"Str","c":"safe"}]}]}"##,
    )
    .unwrap();
    assert_eq!(render(&document), "safe\n");
}

#[test]
fn typst_writer_matches_pinned_plain_text_note_oracle() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/typst/writer/note.json")).unwrap();
    assert_eq!(
        render(&document),
        include_str!("compat/typst/writer/note.expected.typ")
    );
}

#[test]
fn typst_writer_rejects_notes_outside_supported_plain_text_paragraph() {
    let document = folio_formats::json::decode(
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Note","c":[{"t":"Para","c":[{"t":"Emph","c":[{"t":"Str","c":"formatted"}]}]}]}]}]}"#,
    )
    .unwrap();
    let error = render_with_options(&document, &FormatOptions::default()).unwrap_err();
    assert!(error.contains("notes must contain exactly one plain-text paragraph"));
}

#[test]
fn typst_writer_documents_lossy_model_shapes() {
    let document = folio_formats::json::decode(
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Note","c":[{"t":"Para","c":[{"t":"Str","c":"note body"}]}]},{"t":"Space"},{"t":"RawInline","c":["html","<b>not Typst</b>"]}]}]}"#,
    )
    .unwrap();
    assert_eq!(render(&document), "#footnote[note body] \n");
    // The raw inline sibling is omitted; the supported note itself is retained.
}
