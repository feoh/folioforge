use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

fn write(bytes: &[u8]) -> String {
    write_result(bytes).unwrap()
}

fn write_result(bytes: &[u8]) -> Result<String, String> {
    let doc = folio_formats::json::decode(bytes).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer("rst")
        .unwrap()
        .write(&doc, &FormatOptions::default(), &mut context, &mut output)
        .map_err(|error| error.to_string())?;
    String::from_utf8(output.main).map_err(|error| error.to_string())
}

#[test]
fn rst_writer_handles_targets_directives_substitutions_notes_and_unicode_width() {
    let output = write(include_bytes!("compat/rst/writer/independent-probe.json"));
    assert!(output.contains("界面\n===="));
    assert!(output.contains("`anonymous <https://example.org/a>`_"));
    assert!(output.contains(".. _wide-title:"));
    assert!(output.contains("`named target <https://example.org/b>`__"));
    assert!(output.contains(".. note::"));
    assert!(output.contains("   .. warning::"));
    assert!(output.contains("|A symbol|"));
    assert!(output.contains(".. |A symbol| image:: symbol.png"));
    assert!(output.contains("[1]_"));
    assert!(output.contains(".. [1]\n   Footnote content"));
    assert!(output.contains("  continued text"));
    assert!(output.contains(".. raw:: latex"));
}

#[test]
fn rst_writer_matches_the_independent_field_guide_fixture() {
    assert_eq!(
        write(include_bytes!("compat/rst/writer/field-guide.json")),
        include_str!("compat/rst/writer/field-guide.rst")
    );
}

#[test]
fn rst_writer_matches_pandoc_language_code_block_directive() {
    assert_eq!(
        write(include_bytes!("compat/rst/writer/language-code-block.json")),
        include_str!("compat/rst/writer/language-code-block.rst")
    );
}

#[test]
fn rst_writer_renders_simple_tables() {
    let output = write(include_bytes!(
        "fixtures/pandoc-3.14-markdown-simple-table.json"
    ));
    assert_eq!(
        output,
        "===== ==== ======== =======\nRight Left Centered Default\n===== ==== ======== =======\n12    12   12       12\n123   123  123      123\n===== ==== ======== =======\n"
    );
}

#[test]
fn rst_writer_matches_pandoc_multiline_table_shapes() {
    let cases = [
        (
            "pandoc-3.14-markdown-multiline-table.json",
            ".. table:: Caption\n\n   +-------+-------+\n   | One   | Two   |\n   | Head  | More  |\n   +=======+=======+\n   | a     | b     |\n   +-------+-------+\n   | c     | d     |\n   +-------+-------+\n",
        ),
        (
            "pandoc-3.14-markdown-nested-multiline-table.json",
            "- table\n\n  +---+---+\n  | A | B |\n  +===+===+\n  | a | b |\n  +---+---+\n",
        ),
        (
            "../compat/rst/writer/proportional-columns.json",
            "+------------------------------------------+--------------------+------+\n| Topic                                    | Value              | Unit |\n+==========================================+====================+======+\n| Alpha                                    | 42                 | kg   |\n+------------------------------------------+--------------------+------+\n",
        ),
    ];
    for (fixture, expected) in cases {
        let output = write(
            &std::fs::read(format!(
                "{}/tests/fixtures/{fixture}",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap(),
        );
        assert_eq!(output, expected, "{fixture}");
    }
}

#[test]
fn rst_writer_renders_horizontal_column_spans_in_grid_tables() {
    let input = include_bytes!("compat/rst/writer/horizontal-column-span.json");
    let expected = include_str!("compat/rst/writer/horizontal-column-span.rst");
    assert_eq!(write(input), expected);
}

#[test]
fn rst_writer_measures_cells_after_a_span_in_their_actual_column() {
    let output = write(include_bytes!("compat/rst/writer/column-span-widths.json"));
    assert_eq!(
        output,
        include_str!("compat/rst/writer/column-span-widths.rst")
    );
}

#[test]
fn rst_writer_matches_pandoc_multiline_literal_block_inside_block_quote() {
    let input = include_bytes!("compat/rst/writer/multiline-block-quote.json");
    let expected = include_str!("compat/rst/writer/multiline-block-quote.rst");
    assert_eq!(write(input), expected);
}

#[test]
fn rst_writer_renders_code_blocks_inside_grid_table_cells() {
    let output = write(include_bytes!("compat/rst/writer/code-block-cell.json"));
    assert_eq!(
        output,
        ".. table:: Example\n\n   +-----------------------------------+-----------------------------------+\n   | Input                             | Output                            |\n   +===================================+===================================+\n   | prompt                            | ::                                |\n   |                                   |                                   |\n   |                                   |    print(1)                       |\n   +-----------------------------------+-----------------------------------+\n"
    );
}

#[test]
fn rst_writer_bounds_untrusted_proportional_column_widths() {
    let fixture = include_str!("compat/rst/writer/proportional-columns.json");
    let input = fixture.replace("0.6", "1e300");
    let output = write(input.as_bytes());
    assert!(
        output.len() < 10_000,
        "unbounded table output: {} bytes",
        output.len()
    );
}

#[test]
fn rst_writer_handles_empty_document_and_is_registered_output_only() {
    assert_eq!(write(include_bytes!("compat/rst/writer/empty.json")), "\n");
    assert_eq!(
        write(include_bytes!("compat/rst/writer/minimal.json")),
        "Hello, reStructuredText.\n"
    );
    let registry = FormatRegistry::builtins();
    assert!(registry.writer("rst").is_ok());
    assert!(registry.reader("rst").is_ok());
}

fn paragraph(inline: serde_json::Value) -> String {
    let document = serde_json::json!({
        "pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [inline]}],
    });
    write(document.to_string().as_bytes())
}

#[test]
fn a_mark_is_escaped_only_where_markup_could_start_or_end() {
    let text = |text: &str| paragraph(serde_json::json!({"t": "Str", "c": text}));
    assert_eq!(text("# $ * _ x | y"), "# $ * \\_ x | y\n");
    // At the start of a paragraph these would be a list and a line block.
    assert_eq!(text("* a * b"), "\\* a * b\n");
    assert_eq!(text("| a"), "\\| a\n");
}

#[test]
fn code_keeps_its_no_break_spaces() {
    let code = |code: &str| paragraph(serde_json::json!({"t": "Code", "c": [["", [], []], code]}));
    assert_eq!(code("\u{a0}two\u{a0}"), "``\u{a0}two\u{a0}``\n");
    assert_eq!(code(" two\t"), "``two``\n");
    assert_eq!(code("a ` b"), ":literal:`a ` b`\n");
    // Bare, the first backtick would end the role.
    assert_eq!(code("` b"), ":literal:`\\` b`\n");
}

#[test]
fn punctuation_of_any_script_delimits_markup() {
    let text = |text: &str| paragraph(serde_json::json!({"t": "Str", "c": text}));
    assert_eq!(text("a*،b x־|y"), "a\\*،b x־\\|y\n");
    // Pandoc has the brackets outside ASCII the other way round.
    assert_eq!(text("a*「b a*」b"), "a\\*「b a*」b\n");
    assert_eq!(text("a‿*b"), "a‿*b\n");
}
