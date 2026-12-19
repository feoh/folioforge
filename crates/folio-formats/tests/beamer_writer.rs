use folio_core::resource::ResourceOptions;
use folio_formats::ConversionContext;
use folio_formats::beamer::BeamerWriter;
use folio_formats::registry::{BufferedOutput, FormatOptions, Writer};
use std::path::PathBuf;

#[test]
fn beamer_writer_matches_pinned_minimal_slide_with_speaker_notes() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/beamer/writer/minimal-slide.json"))
            .unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    BeamerWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    assert_eq!(
        output.main,
        include_bytes!("compat/beamer/writer/minimal-slide.expected.tex")
    );
}
