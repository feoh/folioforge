//! EPUB 3 writer with deterministic chapter splitting at level-one headers.
use crate::{
    html::HtmlWriter,
    package::write_deterministic_with_first_stored,
    registry::{ArtifactSink, FormatError, FormatOptions, OutputKind, Writer},
};
use folio_core::{
    model::{Block, Document, Inline},
    resource::ConversionContext,
};
use std::collections::BTreeMap;

pub struct Epub3Writer;

fn split_chapters(document: &Document) -> Vec<Document> {
    let mut blocks = Vec::new();
    let mut chapters = Vec::new();
    for block in &document.blocks {
        if matches!(block, Block::Header(1, _, _)) && !blocks.is_empty() {
            let mut chapter = document.clone();
            chapter.blocks = std::mem::take(&mut blocks);
            chapters.push(chapter);
        }
        blocks.push(block.clone());
    }
    if !blocks.is_empty() || chapters.is_empty() {
        let mut chapter = document.clone();
        chapter.blocks = blocks;
        chapters.push(chapter);
    }
    chapters
}

fn chapter_heading_id(chapter: &Document) -> Option<&str> {
    chapter.blocks.iter().find_map(|block| match block {
        Block::Header(1, attr, _) if !attr.identifier.is_empty() => Some(attr.identifier.as_str()),
        _ => None,
    })
}

fn chapter_heading_text(chapter: &Document) -> Option<String> {
    let inlines = chapter.blocks.iter().find_map(|block| match block {
        Block::Header(1, _, inlines) => Some(inlines),
        _ => None,
    })?;
    let text = inlines
        .iter()
        .map(|inline| match inline {
            Inline::Str(text) => text.as_str(),
            Inline::Space | Inline::SoftBreak => " ",
            _ => "",
        })
        .collect::<String>();
    let text = text.trim();
    (!text.is_empty()).then(|| escape_xml_text(text))
}

fn escape_xml_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl Writer for Epub3Writer {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let chapters = split_chapters(document);
        let chapter_files = chapters
            .iter()
            .enumerate()
            .map(|(index, chapter)| {
                let name = if chapters.len() == 1 {
                    "chapter.xhtml".to_owned()
                } else {
                    format!("chapter-{:03}.xhtml", index + 1)
                };
                (name, chapter)
            })
            .collect::<Vec<_>>();
        let mut chapter_xhtml = Vec::with_capacity(chapters.len());
        for (index, (filename, chapter)) in chapter_files.iter().enumerate() {
            let mut chapter_options = options.clone();
            chapter_options.standalone = false;
            let mut output = crate::registry::BufferedOutput::default();
            HtmlWriter::new("html").write(chapter, &chapter_options, context, &mut output)?;
            let mut body = String::from_utf8(output.main).map_err(|error| {
                FormatError::new(
                    "epub",
                    format!("HTML writer emitted invalid UTF-8: {error}"),
                )
            })?;
            for (target_index, (target_file, target)) in chapter_files.iter().enumerate() {
                if index != target_index {
                    if let Some(identifier) = chapter_heading_id(target) {
                        body = body.replace(
                            &format!("href=\"#{identifier}\""),
                            &format!("href=\"{target_file}#{identifier}\""),
                        );
                    }
                }
            }
            chapter_xhtml.push((filename.clone(), format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>Chapter</title></head><body>{body}</body></html>"
            )));
        }
        let manifest = chapter_files.iter().enumerate().map(|(index, (filename, _))| {
            let id = if chapter_files.len() == 1 { "chapter".to_owned() } else { format!("chapter{}", index + 1) };
            format!("<item id=\"{id}\" href=\"text/{filename}\" media-type=\"application/xhtml+xml\"/>")
        }).collect::<String>();
        let spine = (0..chapter_files.len())
            .map(|index| {
                let id = if chapter_files.len() == 1 {
                    "chapter".to_owned()
                } else {
                    format!("chapter{}", index + 1)
                };
                format!("<itemref idref=\"{id}\"/>")
            })
            .collect::<String>();
        let navigation = chapter_files
            .iter()
            .enumerate()
            .map(|(index, (filename, chapter))| {
                let label = chapter_heading_text(chapter)
                    .unwrap_or_else(|| format!("Chapter {}", index + 1));
                let href = chapter_heading_id(chapter).map_or_else(
                    || format!("text/{filename}"),
                    |id| format!("text/{filename}#{id}"),
                );
                format!("<li><a href=\"{href}\">{label}</a></li>")
            })
            .collect::<String>();
        let mut members = BTreeMap::from([
            (
                "META-INF/container.xml".to_owned(),
                b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"EPUB/package.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>".to_vec(),
            ),
            (
                "EPUB/package.opf".to_owned(),
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"book-id\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"book-id\">urn:folioforge:book</dc:identifier><dc:title>Untitled</dc:title><dc:language>en</dc:language></metadata><manifest>{manifest}<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/></manifest><spine>{spine}</spine></package>").into_bytes(),
            ),
            (
                "EPUB/nav.xhtml".to_owned(),
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>Navigation</title></head><body><nav epub:type=\"toc\" id=\"toc\"><h1>Contents</h1><ol>{navigation}</ol></nav></body></html>").into_bytes(),
            ),
        ]);
        for (filename, content) in chapter_xhtml {
            members.insert(format!("EPUB/text/{filename}"), content.into_bytes());
        }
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
