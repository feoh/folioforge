use folio_core::model::Block;
use folio_core::resource::ConversionContext;
use folio_formats::asciidoc::{AsciiDocLegacyWriter, AsciiDocWriter, AsciidoctorWriter};
use folio_formats::registry::{BufferedOutput, FormatOptions, Writer};
use folio_formats::{json, registry::FormatError};

const PROBE: &[u8] = include_bytes!("compat/asciidoc/writer/partial-probe.json");
const MODERN: &str = include_str!("compat/asciidoc/writer/partial-asciidoc.expected");
const LEGACY: &str = include_str!("compat/asciidoc/writer/partial-asciidoc_legacy.expected");
const ASCIIDOCTOR: &str = include_str!("compat/asciidoc/writer/partial-asciidoctor.expected");

fn render(
    writer: &dyn Writer,
    document: &folio_core::model::Document,
) -> Result<String, FormatError> {
    let mut output = BufferedOutput::default();
    writer.write(
        document,
        &FormatOptions::default(),
        &mut ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: std::env::current_dir().expect("working directory"),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas::default(),
            source: None,
        })
        .expect("valid resource context"),
        &mut output,
    )?;
    Ok(String::from_utf8(output.main).expect("AsciiDoc output is UTF-8"))
}

#[test]
fn typed_writers_match_the_pinned_safe_subset_and_preserve_dialect_difference() {
    let document = json::decode(PROBE).expect("valid independent Pandoc JSON fixture");
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), MODERN);
    assert_eq!(render(&AsciiDocLegacyWriter, &document).unwrap(), LEGACY);
    assert_eq!(render(&AsciidoctorWriter, &document).unwrap(), ASCIIDOCTOR);
    assert_eq!(MODERN, ASCIIDOCTOR);
    assert_ne!(MODERN, LEGACY);
}

#[test]
fn typed_writers_match_the_pinned_empty_document_termination() {
    let document = folio_core::model::Document::empty();
    assert_eq!(render(&AsciiDocWriter, &document).unwrap(), "\n");
    assert_eq!(render(&AsciiDocLegacyWriter, &document).unwrap(), "\n");
    assert_eq!(render(&AsciidoctorWriter, &document).unwrap(), "\n");
}

#[test]
fn typed_writers_reject_constructs_outside_the_verified_subset() {
    let mut document = folio_core::model::Document::empty();
    document.blocks.push(Block::HorizontalRule);
    let error = render(&AsciiDocWriter, &document).unwrap_err();
    assert_eq!(error.format, "asciidoc");
    assert!(error.message.contains("only plain paragraphs"));

    document.blocks = vec![Block::Para(vec![folio_core::model::Inline::Str(
        "unsafe *markup*".to_owned(),
    )])];
    assert!(
        render(&AsciiDocLegacyWriter, &document)
            .unwrap_err()
            .message
            .contains("characters outside the verified subset")
    );
}
