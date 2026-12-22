use folio_core::resource::ResourceOptions;
use folio_formats::registry::{
    BufferedOutput, ExtensionOverride, FormatOptions, SyntaxHighlighting, Writer,
};
use folio_formats::{ConversionContext, latex::LatexWriter};
use std::path::PathBuf;

fn render(json: &[u8], options: &FormatOptions) -> String {
    let document = folio_formats::json::decode(json).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    LatexWriter
        .write(&document, options, &mut context, &mut output)
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn latex_code_blocks_use_native_tokens_and_listings_modes() {
    let input = include_bytes!("compat/highlighting/rust-numbered.json");
    let highlighted = render(input, &FormatOptions::default());
    assert_eq!(
        highlighted,
        include_str!("compat/highlighting/rust-numbered.tex")
    );

    let listings = render(
        input,
        &FormatOptions {
            syntax_highlighting: SyntaxHighlighting::Idiomatic,
            ..FormatOptions::default()
        },
    );
    assert!(listings.starts_with("\\begin{lstlisting}[numbers=left, firstnumber=12]\n"));
    assert!(listings.contains("println!(\"answer={}\", answer);"));
    assert!(listings.ends_with("\\end{lstlisting}\n"));

    let plain = render(
        input,
        &FormatOptions {
            syntax_highlighting: SyntaxHighlighting::None,
            ..FormatOptions::default()
        },
    );
    assert!(plain.contains("\\begin{verbatim}\nfn main()"));
    assert!(!plain.contains("\\KeywordTok"));

    let standalone = render(
        input,
        &FormatOptions {
            standalone: true,
            ..FormatOptions::default()
        },
    );
    assert!(standalone.contains("\\usepackage{xcolor,fancyvrb}"));
    assert!(standalone.contains("\\newenvironment{Highlighting}["));
}

#[test]
fn latex_writer_renders_the_independent_ordinary_document_probe() {
    let output = render(
        include_bytes!("compat/latex/writer/independent-probe.json"),
        &FormatOptions::default(),
    );
    for expected in [
        "\\section{Quarterly report}",
        "Revenue rose 12\\% year-over-year.",
        "\\begin{itemize}\n\\tightlist\n\\item\n  Review \\emph{risk} and \\textbf{cash} flow.",
        "Review \\emph{risk} and \\textbf{cash} flow.",
        "\\begin{Highlighting}",
        "\\KeywordTok{SELECT}\\NormalTok{ total }",
        "\\href{https://example.test/report?year=2025&view=full}{Source}",
    ] {
        assert!(
            output.contains(expected),
            "missing {expected:?} in {output:?}"
        );
    }
}

#[test]
fn latex_writer_matches_the_independent_ordinary_report_fixture() {
    let output = render(
        include_bytes!("compat/latex/writer/ordinary-report.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/ordinary-report.expected.tex")
    );
}

#[test]
fn latex_writer_keeps_image_dimensions_and_flattens_formatted_alt_text() {
    let output = render(
        include_bytes!("compat/latex/writer/sized-formatted-alt.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/sized-formatted-alt.expected.tex")
    );
}

#[test]
fn latex_writer_wraps_long_image_alt_text_like_pandoc() {
    let output = render(
        include_bytes!("compat/latex/writer/long-alt.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/long-alt.expected.tex")
    );
}

#[test]
fn latex_writer_matches_empty_input() {
    let output = render(
        include_bytes!("compat/latex/writer/empty.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/empty.expected.tex")
    );
}

#[test]
fn latex_writer_preserves_opaque_tex_input_without_resolving_it() {
    let output = render(
        include_bytes!("compat/latex/writer/raw-tex-input.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/raw-tex-input.expected.tex")
    );
}

#[test]
fn latex_writer_omits_unsupported_raw_formats_as_pandoc_does() {
    let output = render(
        include_bytes!("compat/latex/writer/unsupported-raw-format.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/unsupported-raw-format.expected.tex")
    );
}

#[test]
fn latex_writer_forwards_nested_raw_environment_blocks() {
    let output = render(
        include_bytes!("compat/latex/writer/nested-environments.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/nested-environments.expected.tex")
    );
}

#[test]
fn latex_writer_preserves_figure_caption_and_label() {
    let output = render(
        include_bytes!("compat/latex/writer/figure-caption-label.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/figure-caption-label.expected.tex")
    );
}

#[test]
fn latex_writer_preserves_ordered_list_numbering() {
    let output = render(
        include_bytes!("compat/latex/writer/ordered-list-attributes.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/ordered-list-attributes.expected.tex")
    );
}

#[test]
fn latex_writer_preserves_nested_ordered_list_counters() {
    let output = render(
        include_bytes!("compat/latex/writer/nested-ordered-list.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/nested-ordered-list.expected.tex")
    );
}

#[test]
fn latex_writer_preserves_safe_header_labels() {
    let output = render(
        include_bytes!("compat/latex/writer/header-label.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/header-label.expected.tex")
    );
}

#[test]
fn latex_writer_matches_the_nested_raw_math_and_div_probe() {
    let output = render(
        include_bytes!("compat/latex/writer/probes.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/probes.expected.tex")
    );
}

#[test]
fn latex_writer_raw_tex_output_is_unchanged_by_writer_extension_overrides() {
    let document = include_bytes!("compat/latex/writer/probes.json");
    let expected = include_str!("compat/latex/writer/probes.expected.tex");
    for enabled in [false, true] {
        let options = FormatOptions {
            extensions: vec![ExtensionOverride {
                name: "raw_tex".into(),
                enabled,
            }],
            ..FormatOptions::default()
        };
        assert_eq!(render(document, &options), expected);
    }
}

#[test]
fn latex_writer_matches_the_captioned_tabular_probe() {
    let output = render(
        include_bytes!("compat/latex/writer/captioned-tabular.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/captioned-tabular.expected.tex")
    );
}

#[test]
fn latex_writer_matches_the_pinned_simple_plain_text_note_probe() {
    let output = render(
        include_bytes!("compat/latex/writer/simple-note.json"),
        &FormatOptions::default(),
    );
    assert_eq!(
        output,
        include_str!("compat/latex/writer/simple-note.expected.tex")
    );
}

#[test]
fn latex_writer_rejects_unsupported_note_structures() {
    let mut json: serde_json::Value =
        serde_json::from_slice(include_bytes!("compat/latex/writer/simple-note.json")).unwrap();
    *json.pointer_mut("/blocks/0/c/3/c/0/c/0").unwrap() = serde_json::json!({
        "t": "Strong",
        "c": [{"t": "Str", "c": "carefully"}]
    });
    let document = folio_formats::json::decode(&serde_json::to_vec(&json).unwrap()).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    let error = LatexWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap_err();
    assert!(error.to_string().contains("plain-text paragraph"));
}

#[test]
fn latex_writer_rejects_table_cell_spans_instead_of_flattening_them() {
    let mut json: serde_json::Value =
        serde_json::from_slice(include_bytes!("compat/latex/writer/captioned-tabular.json"))
            .unwrap();
    *json.pointer_mut("/blocks/0/c/4/0/3/0/1/0/2").unwrap() = serde_json::json!(2);
    let document = folio_formats::json::decode(&serde_json::to_vec(&json).unwrap()).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    let error = LatexWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap_err();
    assert!(error.to_string().contains("spans are unsupported"));
}

#[test]
fn latex_writer_rejects_rows_without_matching_column_declarations() {
    let mut json: serde_json::Value =
        serde_json::from_slice(include_bytes!("compat/latex/writer/captioned-tabular.json"))
            .unwrap();
    *json.pointer_mut("/blocks/0/c/2").unwrap() = serde_json::json!([]);
    let document = folio_formats::json::decode(&serde_json::to_vec(&json).unwrap()).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    let error = LatexWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap_err();
    assert!(error.to_string().contains("without declared columns"));
}

#[test]
fn latex_writer_minimal_and_standalone_are_well_formed_fragments() {
    let minimal = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"hello"}]}]}"#;
    assert_eq!(render(minimal, &FormatOptions::default()), "hello\n");
    let output = render(
        minimal,
        &FormatOptions {
            standalone: true,
            ..FormatOptions::default()
        },
    );
    assert!(output.starts_with("\\documentclass{article}\n"));
    assert!(output.contains("\\usepackage[normalem]{ulem}\n"));
    assert!(output.contains("\\begin{document}\nhello\n"), "{output:?}");
    assert!(output.contains("\\providecommand{\\tightlist}"));
    assert!(output.ends_with("\\end{document}\n"));
}
