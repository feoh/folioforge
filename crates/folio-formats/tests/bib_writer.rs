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
fn bibtex_and_biblatex_writers_match_their_pinned_profiles() {
    let registry = FormatRegistry::builtins();
    for name in ["bibtex", "biblatex"] {
        assert!(registry.names(Direction::Output).contains(&name));
        assert!(registry.reader(name).is_err());
        assert_eq!(
            registry.writer(name).unwrap().output_kind(),
            OutputKind::Text
        );
    }

    let cases = [
        (
            "bibtex",
            include_bytes!("compat/bib/writer/field-notes.json").as_slice(),
            include_bytes!("compat/bib/writer/field-notes.bib").as_slice(),
        ),
        (
            "bibtex",
            include_bytes!("compat/bib/writer/empty.json").as_slice(),
            include_bytes!("compat/bib/writer/empty.bib").as_slice(),
        ),
        (
            "biblatex",
            include_bytes!("compat/bib/writer/field-notes.json").as_slice(),
            include_bytes!("compat/bib/writer/field-notes.biblatex").as_slice(),
        ),
        (
            "biblatex",
            include_bytes!("compat/bib/writer/empty.json").as_slice(),
            include_bytes!("compat/bib/writer/empty.biblatex").as_slice(),
        ),
    ];
    for (format, source, expected) in cases {
        let document = folio_formats::json::decode(source).unwrap();
        let mut output = BufferedOutput::default();
        registry
            .writer(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, expected, "{format}");
    }
}

#[test]
fn standalone_bibliography_output_is_identical_to_fragment_output() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/bib/writer/field-notes.json")).unwrap();
    for (format, expected) in [
        (
            "bibtex",
            include_bytes!("compat/bib/writer/field-notes.bib").as_slice(),
        ),
        (
            "biblatex",
            include_bytes!("compat/bib/writer/field-notes.biblatex").as_slice(),
        ),
    ] {
        let options = FormatOptions {
            standalone: true,
            ..FormatOptions::default()
        };
        let mut output = BufferedOutput::default();
        FormatRegistry::builtins()
            .writer(format)
            .unwrap()
            .write(&document, &options, &mut context(), &mut output)
            .unwrap();
        assert_eq!(output.main, expected, "{format}");
    }
}
