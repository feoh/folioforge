//! Checks the bibliography writers against output recorded from Pandoc 3.14.
use folio_core::resource::{ConversionContext, ResourceOptions};
use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use std::path::PathBuf;

const PROBES: &str = "tests/compat/bib/writer";

fn convert(reader: &str, writer: &str, input: &str) -> String {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let source = std::fs::read(format!("{PROBES}/{input}")).unwrap();
    let registry = FormatRegistry::builtins();
    let options = FormatOptions::default();
    let document = registry
        .reader(reader)
        .unwrap()
        .read(&source, &options, &mut context)
        .unwrap();
    let mut output = BufferedOutput::default();
    registry
        .writer(writer)
        .unwrap()
        .write(&document, &options, &mut context, &mut output)
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn bibliography_writers_match_pandoc_314() {
    for (name, reader, extension) in [
        ("entry-types", "csljson", "csl.json"),
        ("titles", "csljson", "csl.json"),
        ("dates-names-text", "csljson", "csl.json"),
        ("all-fields", "markdown", "md"),
        ("metadata-forms", "markdown", "md"),
    ] {
        for writer in ["biblatex", "bibtex", "csljson"] {
            let expected = std::fs::read_to_string(format!("{PROBES}/{name}.{writer}")).unwrap();
            let actual = convert(reader, writer, &format!("{name}.{extension}"));
            assert_eq!(actual, expected.replace("\r\n", "\n"), "{name} to {writer}");
        }
    }
}
