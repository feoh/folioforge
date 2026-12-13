use folio_formats::registry::{BufferedOutput, Direction, FormatOptions, FormatRegistry};
use folio_formats::writer::WrapMode;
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
fn markua_wrap_modes_match_pandoc_3_14() {
    let registry = FormatRegistry::builtins();
    let document =
        folio_formats::json::decode(include_bytes!("compat/markua/writer/wrap.json")).unwrap();
    let cases = [
        (
            FormatOptions::default(),
            include_bytes!("compat/markua/writer/wrap-default.markua").as_slice(),
        ),
        (
            FormatOptions {
                columns: 36,
                wrap: WrapMode::Auto,
                ..FormatOptions::default()
            },
            include_bytes!("compat/markua/writer/wrap-auto.markua").as_slice(),
        ),
        (
            FormatOptions {
                columns: 36,
                wrap: WrapMode::None,
                ..FormatOptions::default()
            },
            include_bytes!("compat/markua/writer/wrap-none.markua").as_slice(),
        ),
        (
            FormatOptions {
                columns: 36,
                wrap: WrapMode::Preserve,
                ..FormatOptions::default()
            },
            include_bytes!("compat/markua/writer/wrap-preserve.markua").as_slice(),
        ),
    ];
    for (options, expected) in cases {
        let mut output = BufferedOutput::default();
        registry
            .writer("markua")
            .unwrap()
            .write(&document, &options, &mut context(), &mut output)
            .unwrap();
        assert_eq!(output.main, expected, "{options:?}");
    }
}

#[test]
fn markua_writer_matches_pinned_probe_and_empty_document() {
    let registry = FormatRegistry::builtins();
    assert!(registry.names(Direction::Output).contains(&"markua"));
    let cases = [
        (
            include_bytes!("compat/markua/writer/independent-probe.json").as_slice(),
            include_bytes!("compat/markua/writer/independent-probe.markua").as_slice(),
        ),
        (
            include_bytes!("compat/markua/writer/minimal.json").as_slice(),
            include_bytes!("compat/markua/writer/minimal.markua").as_slice(),
        ),
        (
            include_bytes!("compat/markua/writer/notes.json").as_slice(),
            include_bytes!("compat/markua/writer/notes.markua").as_slice(),
        ),
        (
            include_bytes!("fixtures/pandoc-3.14-markdown-simple-table.json").as_slice(),
            include_bytes!("compat/markua/writer/table.markua").as_slice(),
        ),
        (
            include_bytes!("compat/man/writer/empty.json").as_slice(),
            b"\n".as_slice(),
        ),
    ];
    for (source, expected) in cases {
        let document = folio_formats::json::decode(source).unwrap();
        let mut output = BufferedOutput::default();
        registry
            .writer("markua")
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
