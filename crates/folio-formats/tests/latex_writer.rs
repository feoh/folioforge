use folio_core::resource::ResourceOptions;
use folio_formats::registry::{BufferedOutput, FormatOptions, Writer};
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
        "\\begin{verbatim}",
        "SELECT total FROM orders WHERE total > 0;",
        "\\href{https://example.test/report?year=2025&view=full}{Source}",
    ] {
        assert!(
            output.contains(expected),
            "missing {expected:?} in {output:?}"
        );
    }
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
    assert!(output.contains("\\begin{document}\nhello\n"), "{output:?}");
    assert!(output.ends_with("\\end{document}\n"));
}
