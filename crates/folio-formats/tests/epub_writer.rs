use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::io::Cursor;

const FIXTURE: &[u8] = include_bytes!("compat/epub/writer/ordinary.json");
const TWO_CHAPTER_FIXTURE: &[u8] =
    include_bytes!("compat/epub/writer/two-chapters-cross-link.json");

#[test]
fn epub_writer_emits_a_deterministic_epub3_package_for_an_ordinary_document() {
    let registry = FormatRegistry::builtins();
    assert!(registry.writer("epub").is_ok());
    assert!(registry.writer("epub3").is_err());
    assert_eq!(
        registry.output_kind("epub").unwrap(),
        folio_formats::registry::OutputKind::Binary
    );
    let document = folio_formats::json::decode(FIXTURE).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::path::PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut first = BufferedOutput::default();
    registry
        .writer("epub")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut first,
        )
        .unwrap();
    let mut second = BufferedOutput::default();
    registry
        .writer("epub")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut second,
        )
        .unwrap();
    assert_eq!(first.main, second.main);
    assert!(first.named.is_empty());

    let mut package =
        folio_formats::package::Package::open(Cursor::new(first.main), Default::default()).unwrap();
    assert_eq!(package.read("mimetype").unwrap(), b"application/epub+zip");
    assert_eq!(package.read("EPUB/text/chapter.xhtml").unwrap(), b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>Chapter</title></head><body><p>EPUB writer fixture.</p>\n</body></html>");
    let opf = String::from_utf8(package.read("EPUB/package.opf").unwrap()).unwrap();
    assert!(opf.contains("version=\"3.0\""));
    assert!(opf.contains("idref=\"chapter\""));
    assert!(opf.contains("properties=\"nav\""));
}

#[test]
fn epub_writer_splits_two_chapters_and_rebases_cross_chapter_links() {
    let registry = FormatRegistry::builtins();
    let document = folio_formats::json::decode(TWO_CHAPTER_FIXTURE).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::path::PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    registry
        .writer("epub")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();

    let mut package =
        folio_formats::package::Package::open(Cursor::new(output.main), Default::default())
            .unwrap();
    let chapter_one =
        String::from_utf8(package.read("EPUB/text/chapter-001.xhtml").unwrap()).unwrap();
    let chapter_two =
        String::from_utf8(package.read("EPUB/text/chapter-002.xhtml").unwrap()).unwrap();
    assert!(chapter_one.contains("<a href=\"chapter-002.xhtml#second\">the second chapter</a>"));
    assert!(chapter_one.contains("<h1 id=\"first\">First</h1>"));
    assert!(chapter_two.contains("<h1 id=\"second\"><em>Second</em></h1>"));
    assert!(chapter_two.contains("<p>Target</p>"));
    let opf = String::from_utf8(package.read("EPUB/package.opf").unwrap()).unwrap();
    assert!(opf.contains("href=\"text/chapter-001.xhtml\""));
    assert!(opf.contains("href=\"text/chapter-002.xhtml\""));
    assert!(opf.contains("<itemref idref=\"chapter1\"/><itemref idref=\"chapter2\"/>"));
    let nav = String::from_utf8(package.read("EPUB/nav.xhtml").unwrap()).unwrap();
    assert!(nav.contains("href=\"text/chapter-001.xhtml#first\">First</a>"));
    assert!(nav.contains("href=\"text/chapter-002.xhtml#second\"><em>Second</em></a>"));
}

#[test]
fn epub_is_registered_as_a_writer_but_other_profiles_are_not_claimed() {
    let registry = FormatRegistry::builtins();
    assert!(registry.writer("epub").is_ok());
    assert!(registry.writer("epub3").is_err());
    assert!(registry.writer("epub2").is_err());
    assert!(registry.reader("epub").is_ok());
}
