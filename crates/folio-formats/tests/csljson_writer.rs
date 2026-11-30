use folio_formats::registry::{
    BufferedOutput, Direction, FormatOptions, FormatRegistry, OutputKind,
};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

fn context() -> ConversionContext {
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
fn csljson_writer_matches_reference_fixtures_and_is_output_only() {
    let registry = FormatRegistry::builtins();
    assert!(registry.names(Direction::Output).contains(&"csljson"));
    assert!(registry.reader("csljson").is_err());
    assert_eq!(
        registry.writer("csljson").unwrap().output_kind(),
        OutputKind::Text
    );

    let cases = [
        (
            include_bytes!("compat/csl/writer/field-notes.json").as_slice(),
            include_bytes!("compat/csl/writer/field-notes.csljson").as_slice(),
        ),
        (
            include_bytes!("compat/csl/writer/empty.json").as_slice(),
            include_bytes!("compat/csl/writer/empty.csljson").as_slice(),
        ),
        (
            include_bytes!("compat/csl/writer/malformed-references.json").as_slice(),
            include_bytes!("compat/csl/writer/malformed-references.csljson").as_slice(),
        ),
        (
            include_bytes!("compat/csl/writer/duplicate-ids.json").as_slice(),
            include_bytes!("compat/csl/writer/duplicate-ids.csljson").as_slice(),
        ),
        (
            include_bytes!("compat/csl/writer/document-body-ignored.json").as_slice(),
            include_bytes!("compat/csl/writer/document-body-ignored.csljson").as_slice(),
        ),
    ];

    for (source, expected) in cases {
        let document = folio_formats::json::decode(source).unwrap();
        let mut output = BufferedOutput::default();
        registry
            .writer("csljson")
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, expected);
    }
}

#[test]
fn csljson_standalone_is_identical_to_fragment_output() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/csl/writer/field-notes.json")).unwrap();
    let options = FormatOptions {
        standalone: true,
        ..FormatOptions::default()
    };
    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer("csljson")
        .unwrap()
        .write(&document, &options, &mut context(), &mut output)
        .unwrap();
    assert_eq!(
        output.main,
        include_bytes!("compat/csl/writer/field-notes.csljson")
    );
}
