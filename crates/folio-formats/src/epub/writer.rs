//! EPUB 3 writer for a single linear XHTML chapter.
use crate::{
    html::HtmlWriter,
    package::write_deterministic_with_first_stored,
    registry::{ArtifactSink, FormatError, FormatOptions, OutputKind, Writer},
};
use folio_core::{model::Document, resource::ConversionContext};
use std::collections::BTreeMap;

pub struct Epub3Writer;

impl Writer for Epub3Writer {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut chapter_options = options.clone();
        chapter_options.standalone = false;
        let mut chapter = crate::registry::BufferedOutput::default();
        HtmlWriter::new("html").write(document, &chapter_options, context, &mut chapter)?;
        let chapter_xhtml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>Chapter</title></head><body>{}</body></html>",
            String::from_utf8(chapter.main).map_err(|error| FormatError::new(
                "epub",
                format!("HTML writer emitted invalid UTF-8: {error}")
            ))?
        );
        let members = BTreeMap::from([
            (
                "META-INF/container.xml".to_owned(),
                b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"EPUB/package.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>".to_vec(),
            ),
            (
                "EPUB/package.opf".to_owned(),
                b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"book-id\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"book-id\">urn:folioforge:book</dc:identifier><dc:title>Untitled</dc:title><dc:language>en</dc:language></metadata><manifest><item id=\"chapter\" href=\"text/chapter.xhtml\" media-type=\"application/xhtml+xml\"/><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/></manifest><spine><itemref idref=\"chapter\"/></spine></package>".to_vec(),
            ),
            (
                "EPUB/nav.xhtml".to_owned(),
                b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>Navigation</title></head><body><nav epub:type=\"toc\" id=\"toc\"><h1>Contents</h1><ol><li><a href=\"text/chapter.xhtml\">Chapter</a></li></ol></nav></body></html>".to_vec(),
            ),
            ("EPUB/text/chapter.xhtml".to_owned(), chapter_xhtml.into_bytes()),
        ]);
        let bytes =
            write_deterministic_with_first_stored("mimetype", b"application/epub+zip", &members)
                .map_err(|error| FormatError::new("epub", error.to_string()))?;
        sink.write_main(&bytes)
            .map_err(|error| FormatError::new("epub", error.to_string()))
    }

    fn output_kind(&self) -> OutputKind {
        OutputKind::Binary
    }
}
