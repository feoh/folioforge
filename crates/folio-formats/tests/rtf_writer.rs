use folio_formats::registry::{
    BufferedOutput, Direction, FormatOptions, FormatRegistry, OutputKind,
};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

#[test]
fn rtf_writer_matches_pinned_fragment_and_standalone_outputs() {
    let registry = FormatRegistry::builtins();
    assert!(registry.names(Direction::Output).contains(&"rtf"));
    assert!(registry.reader("rtf").is_ok());
    assert_eq!(
        registry.writer("rtf").unwrap().output_kind(),
        OutputKind::Text
    );

    let document =
        folio_formats::json::decode(include_bytes!("compat/rtf/writer/field-notes.json")).unwrap();
    for (standalone, expected) in [
        (
            false,
            include_bytes!("compat/rtf/writer/field-notes.rtf").as_slice(),
        ),
        (
            true,
            include_bytes!("compat/rtf/writer/field-notes-standalone.rtf").as_slice(),
        ),
    ] {
        let options = FormatOptions {
            standalone,
            ..FormatOptions::default()
        };
        let mut output = BufferedOutput::default();
        registry
            .writer("rtf")
            .unwrap()
            .write(&document, &options, &mut context(), &mut output)
            .unwrap();
        assert_eq!(output.main, expected, "standalone={standalone}");
    }
}

#[test]
fn rtf_empty_fragment_and_standalone_match_reference() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/rtf/writer/empty.json")).unwrap();
    let registry = FormatRegistry::builtins();
    for (standalone, expected) in [
        (
            false,
            include_bytes!("compat/rtf/writer/empty.rtf").as_slice(),
        ),
        (
            true,
            include_bytes!("compat/rtf/writer/empty-standalone.rtf").as_slice(),
        ),
    ] {
        let options = FormatOptions {
            standalone,
            ..FormatOptions::default()
        };
        let mut output = BufferedOutput::default();
        registry
            .writer("rtf")
            .unwrap()
            .write(&document, &options, &mut context(), &mut output)
            .unwrap();
        assert_eq!(output.main, expected, "standalone={standalone}");
    }
}

#[test]
fn rtf_zero_width_columns_use_remaining_table_width() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/xml/writer/zero-column-widths.json"))
            .unwrap();
    let registry = FormatRegistry::builtins();
    let mut output = BufferedOutput::default();
    registry
        .writer("rtf")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap();

    let output = String::from_utf8(output.main).unwrap();
    assert!(output.contains("\\cellx8640"));
    assert!(output.contains("\\cellx4320\\cellx8640"));
    assert!(output.contains("\\cellx0\\cellx4320"));
}

#[test]
fn lists_notes_and_tables_match_the_reference() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/rtf/writer/sail-mending.json")).unwrap();
    for (standalone, expected) in [
        (
            false,
            include_bytes!("compat/rtf/writer/sail-mending.rtf").as_slice(),
        ),
        (
            true,
            include_bytes!("compat/rtf/writer/sail-mending-standalone.rtf").as_slice(),
        ),
    ] {
        let options = FormatOptions {
            standalone,
            table_of_contents: standalone,
            ..FormatOptions::default()
        };
        let mut output = BufferedOutput::default();
        let mut context = context();
        FormatRegistry::builtins()
            .writer("rtf")
            .unwrap()
            .write(&document, &options, &mut context, &mut output)
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.main),
            String::from_utf8_lossy(expected),
            "standalone={standalone}"
        );
        assert_eq!(context.take_warnings().len(), 2);
    }
}
