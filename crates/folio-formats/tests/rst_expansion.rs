use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::Path;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/compat/rst/reader/expansion/index.rst"
);

fn convert(target: &str) -> String {
    let input = Path::new(FIXTURE);
    let root = input.parent().expect("fixture directory");
    let bytes = std::fs::read(input).expect("portable RST fixture");
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: root.to_owned(),
        allowed_roots: vec![root.to_owned()],
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: Some(input.to_string_lossy().into_owned()),
    })
    .unwrap();
    let registry = FormatRegistry::builtins();
    let document = registry
        .reader("rst")
        .unwrap()
        .read(&bytes, &FormatOptions::default(), &mut context)
        .unwrap();
    let mut output = BufferedOutput::default();
    registry
        .writer(target)
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn nested_toctrees_and_includes_expand_natively_to_markdown_and_asciidoc() {
    let markdown = convert("markdown");
    assert!(markdown.contains("# Home"));
    assert!(markdown.contains("# Child Page"));
    assert!(markdown.contains("## Included section"));
    assert!(markdown.contains("# Nested Chapter"));
    assert!(markdown.contains("Expanded from a nested toctree."));
    assert!(markdown.contains("Content from the included source file."));
    assert!(!markdown.contains(".. toctree::"));
    assert!(!markdown.contains(".. include::"));

    let asciidoc = convert("asciidoc");
    assert!(asciidoc.contains("== Home"));
    assert!(asciidoc.contains("== Child Page"));
    assert!(asciidoc.contains("=== Included section"));
    assert!(asciidoc.contains("== Nested Chapter"));
    assert!(asciidoc.contains("Expanded from a nested toctree."));
    assert!(asciidoc.contains("Content from the included source file."));
    assert!(!asciidoc.contains(".. toctree::"));
    assert!(!asciidoc.contains(".. include::"));
}
