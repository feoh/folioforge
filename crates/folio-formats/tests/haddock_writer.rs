use folio_core::model::Document;
use folio_formats::ConversionContext;
use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};

fn render(document: &Document, options: FormatOptions) -> String {
    let registry = FormatRegistry::builtins();
    let writer = registry.writer("haddock").unwrap();
    let mut context = ConversionContext::new(folio_formats::ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    writer
        .write(document, &options, &mut context, &mut output)
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn haddock_fixture_keeps_link_and_code_semantics_distinct_and_escapes_text() {
    let document = folio_formats::json::decode(include_bytes!(
        "compat/haddock/writer/independent-probe.json"
    ))
    .unwrap();
    let output = render(&document, FormatOptions::default());
    assert!(output.contains("<#Data.Map.Map qualified identifier>"));
    assert!(output.contains("<Data.List module>"));
    assert!(output.contains("@code@"));
    assert!(!output.contains("<code"));
    assert!(output.contains("> first line\n> second line"));
    assert!(output.contains(r"slash \/"), "{output:?}");
    assert!(output.contains(r"backslash \\ and"), "{output:?}");
    assert!(output.contains("markup \\@code\\@."));
}

#[test]
fn haddock_empty_and_lossy_documents_are_safe() {
    let empty =
        folio_formats::json::decode(include_bytes!("compat/haddock/writer/empty.json")).unwrap();
    assert_eq!(render(&empty, FormatOptions::default()), "\n");
    let lossy =
        folio_formats::json::decode(include_bytes!("compat/haddock/writer/lossy.json")).unwrap();
    let output = render(&lossy, FormatOptions::default());
    assert_eq!(output, "kept prose\n");
}

#[test]
fn haddock_standalone_option_uses_the_template_path() {
    let document = Document::empty();
    let fragment = render(&document, FormatOptions::default());
    let standalone = render(
        &document,
        FormatOptions {
            standalone: true,
            ..Default::default()
        },
    );
    assert_eq!(fragment, "\n");
    assert_eq!(standalone, "");
}
