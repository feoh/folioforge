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
fn rst_writer_rejects_spanned_tables_with_overflowing_explicit_proportions() {
    let mut json: serde_json::Value =
        serde_json::from_slice(include_bytes!("compat/rst/writer/column-span-widths.json"))
            .unwrap();
    let table = json.pointer_mut("/blocks/0/c").unwrap();
    for (column, proportion) in table[2]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip([0.7, 0.2, 0.1])
    {
        column[1] = serde_json::json!({"t": "ColWidth", "c": proportion});
    }
    let error = write_result(&serde_json::to_vec(&json).unwrap()).unwrap_err();
    assert!(error.contains("overflowing content under explicit proportions"));
}

#[test]
fn rst_writer_rejects_column_spans_when_the_table_is_not_a_grid() {
    let mut json: serde_json::Value = serde_json::from_slice(include_bytes!(
        "compat/rst/writer/horizontal-column-span.json"
    ))
    .unwrap();
    for column in json
        .pointer_mut("/blocks/0/c/2")
        .unwrap()
        .as_array_mut()
        .unwrap()
    {
        column[1] = serde_json::json!({"t": "ColWidthDefault"});
    }
    let error = write_result(&serde_json::to_vec(&json).unwrap()).unwrap_err();
    assert!(error.contains("non-grid column spans"), "{error}");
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
fn rst_writer_rejects_row_spans_and_unsupported_cells() {
    let input = include_bytes!("compat/rst/writer/span-and-block-cells.json");
    let error = write_result(input).unwrap_err();
    assert!(error.contains("row spans"), "{error}");
}

#[test]
fn rst_writer_rejects_table_cells_whose_references_would_be_lost() {
    let mut json: serde_json::Value = serde_json::from_slice(include_bytes!(
        "fixtures/pandoc-3.14-markdown-simple-table.json"
    ))
    .unwrap();
    *json.pointer_mut("/blocks/0/c/3/1/0/1/0/4/0/c/0").unwrap() = serde_json::json!({
        "t": "Note",
        "c": [{"t": "Para", "c": [{"t": "Str", "c": "table note"}]}]
    });
    let error = write_result(&serde_json::to_vec(&json).unwrap()).unwrap_err();
    assert!(error.contains("table images and notes are unsupported"));
}

#[test]
fn rst_writer_bounds_untrusted_proportional_column_widths() {
    let fixture = include_str!("compat/rst/writer/proportional-columns.json");
    let input = fixture.replace("0.6", "1e300");
    let output = write(input.as_bytes());
    assert!(
        output.len() < 1_000,
        "unbounded table output: {} bytes",
        output.len()
    );
}

#[test]
fn rst_writer_rejects_targets_that_can_inject_restructuredtext_markup() {
    let link = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Link","c":[["",[],[]],[{"t":"Str","c":"link"}],["https://example.org/`\n.. raw:: html",""]]}]}]}"#;
    let error = write_result(link).unwrap_err();
    assert!(
        error.contains("reStructuredText delimiter characters"),
        "{error}"
    );

    let image = String::from_utf8(link.to_vec())
        .unwrap()
        .replace("\"Link\"", "\"Image\"");
    let error = write_result(image.as_bytes()).unwrap_err();
    assert!(
        error.contains("reStructuredText delimiter characters"),
        "{error}"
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
