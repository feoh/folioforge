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

#[test]
fn beamer_writer_keeps_adjacent_speaker_notes_in_separate_note_commands() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/beamer/writer/multiple-notes.json"))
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
        include_bytes!("compat/beamer/writer/multiple-notes.expected.tex")
    );
}

#[test]
fn beamer_writer_preserves_text_in_deeply_nested_notes() {
    let document = folio_formats::json::decode(include_bytes!(
        "compat/robustness/reader/notes-in-notes.djot.expected.json"
    ))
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
    let output = String::from_utf8(output.main).unwrap();
    assert_eq!(output.matches("Oak.").count(), 3);
}

#[test]
fn beamer_writer_emits_a_section_for_a_title_level_header() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/beamer/writer/title-only.json"))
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
            &FormatOptions {
                slide_level: Some(2),
                ..FormatOptions::default()
            },
            &mut context,
            &mut output,
        )
        .unwrap();
    assert_eq!(
        output.main,
        include_bytes!("compat/beamer/writer/title-only.expected.tex")
    );
}

#[test]
fn beamer_writer_splits_frames_on_horizontal_rules() {
    let document = folio_formats::json::decode(include_bytes!(
        "compat/beamer/writer/horizontal-rule-split.json"
    ))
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
            &FormatOptions {
                slide_level: Some(1),
                ..FormatOptions::default()
            },
            &mut context,
            &mut output,
        )
        .unwrap();
    assert_eq!(
        output.main,
        include_bytes!("compat/beamer/writer/horizontal-rule-split.expected.tex")
    );
}

#[test]
fn beamer_writer_places_content_under_a_title_level_section() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/beamer/writer/title-with-body.json"))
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
            &FormatOptions {
                slide_level: Some(2),
                ..FormatOptions::default()
            },
            &mut context,
            &mut output,
        )
        .unwrap();
    assert_eq!(
        output.main,
        include_bytes!("compat/beamer/writer/title-with-body.expected.tex")
    );
}
