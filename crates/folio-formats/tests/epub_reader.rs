use folio_core::resource::ConversionContext;
use folio_formats::{
    ResourceOptions,
    registry::{FormatOptions, FormatRegistry},
};
use std::{
    io::{Cursor, Write},
    path::PathBuf,
};
use zip::{ZipWriter, write::SimpleFileOptions};

fn epub() -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    for (name, data) in [
        (
            "META-INF/container.xml",
            r#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book/package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        ),
        (
            "book/package.opf",
            r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Handmade book</dc:title><dc:creator>Independent Author</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="second" href="text/second.xhtml" media-type="application/xhtml+xml"/><item id="first" href="text/first.xhtml" media-type="application/xhtml+xml"/><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/></manifest><spine><itemref idref="first"/><itemref idref="second"/></spine></package>"#,
        ),
        (
            "book/text/first.xhtml",
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>First</title></head><body><h1>Chapter one</h1><p>First chapter.</p></body></html>",
        ),
        (
            "book/text/second.xhtml",
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1>Chapter two</h1><p>Second chapter.</p></body></html>",
        ),
        (
            "book/nav.xhtml",
            "<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><body><nav epub:type=\"toc\"><h1>Contents</h1><ol><li><a href=\"text/first.xhtml\">Navigation-only chapter label</a><ol><li><a href=\"text/first.xhtml#section\">Nested navigation-only label</a></li></ol></li></ol></nav></body></html>",
        ),
    ] {
        zip.start_file(name, options).unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

#[test]
fn epub_resolves_rootfile_and_concatenates_chapters_in_spine_order() {
    let registry = FormatRegistry::builtins();
    assert!(
        registry
            .canonical_name(folio_formats::registry::Direction::Input, "epub")
            .is_some()
    );
    let doc = registry
        .reader("epub")
        .unwrap()
        .read(&epub(), &FormatOptions::default(), &mut context())
        .unwrap();
    assert_eq!(
        doc.metadata["title"],
        folio_core::model::MetaValue::Inlines(vec![folio_core::model::Inline::Str(
            "Handmade book".into(),
        )])
    );
    assert_eq!(
        doc.metadata["language"],
        folio_core::model::MetaValue::Inlines(vec![folio_core::model::Inline::Str("en".into())])
    );
    assert!(doc.blocks.len() >= 2);
    let chapter_source_spans: Vec<_> = doc
        .blocks
        .iter()
        .filter_map(|block| match block {
            folio_core::model::Block::Para(inlines) => match inlines.as_slice() {
                [folio_core::model::Inline::Span(attr, children)] if children.is_empty() => {
                    Some(attr.identifier.as_str())
                }
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(chapter_source_spans, ["first.xhtml", "second.xhtml"]);
    let serialized = format!("{:?}", doc.blocks);
    let first = serialized.find("Str(\"First\")");
    let second = serialized.find("Str(\"Second\")");
    assert!(
        first.is_some() && second.is_some() && first < second,
        "blocks: {serialized}"
    );
    assert!(
        !serialized.contains("Navigation-only chapter label")
            && !serialized.contains("Nested navigation-only label"),
        "EPUB3 navigation must not be imported as chapter content: {serialized}"
    );
}

#[test]
fn epub2_ncx_labels_are_omitted_while_spine_chapters_are_read() {
    let source = include_bytes!("compat/epub/reader/epub2-ncx.epub");
    let doc = FormatRegistry::builtins()
        .reader("epub")
        .unwrap()
        .read(source, &FormatOptions::default(), &mut context())
        .unwrap();

    let serialized = format!("{:?}", doc.blocks);
    assert!(!serialized.contains("NCX-only first chapter label"));
    assert!(!serialized.contains("NCX-only second chapter label"));
    let first = serialized.find("Str(\"First\")");
    let second = serialized.find("Str(\"Second\")");
    assert!(
        first.is_some() && second.is_some() && first < second,
        "blocks: {serialized}"
    );
    assert!(serialized.contains("chapter1.xhtml"));
    assert!(serialized.contains("chapter2.xhtml"));
}

#[test]
fn epub_omits_non_linear_spine_items() {
    let source = include_bytes!("compat/epub/reader/linear-no.epub");
    let doc = FormatRegistry::builtins()
        .reader("epub")
        .unwrap()
        .read(source, &FormatOptions::default(), &mut context())
        .unwrap();

    let serialized = format!("{:?}", doc.blocks);
    assert!(serialized.contains("Str(\"Main\")"));
    assert!(!serialized.contains("Supplement"));
}

#[test]
fn epub_resolves_manifested_relative_image_into_media_store() {
    let source = include_bytes!("compat/epub/reader/linked-image.epub");
    let doc = FormatRegistry::builtins()
        .reader("epub")
        .unwrap()
        .read(source, &FormatOptions::default(), &mut context())
        .unwrap();

    assert_eq!(doc.media_references.len(), 1);
    let reference = &doc.media_references[0];
    assert_eq!(reference.logical_path, "images/cover.png");
    let asset = doc.media.get(&reference.digest).unwrap();
    assert_eq!(asset.media_type.as_deref(), Some("image/png"));
    assert_eq!(
        asset.bytes.as_ref(),
        include_bytes!("compat/epub/reader/linked-image/OPS/images/cover.png")
    );
    let folio_core::model::Block::Para(inlines) = &doc.blocks[2] else {
        panic!("expected chapter paragraph with image: {:?}", doc.blocks);
    };
    let folio_core::model::Inline::Image(_, _, target) = &inlines[2] else {
        panic!("expected image after the paragraph label: {inlines:?}");
    };
    assert_eq!(target.url, "images/cover.png");
}

#[test]
fn epub_resolves_percent_encoded_manifested_image_paths() {
    let source = include_bytes!("compat/epub/reader/percent-encoded-image.epub");
    let doc = FormatRegistry::builtins()
        .reader("epub")
        .unwrap()
        .read(source, &FormatOptions::default(), &mut context())
        .unwrap();

    assert_eq!(doc.media_references.len(), 1);
    assert_eq!(
        doc.media_references[0].logical_path,
        "images/cover image.png"
    );
    let asset = doc.media.get(&doc.media_references[0].digest).unwrap();
    assert_eq!(asset.bytes.as_ref(), b"png bytes");
    let folio_core::model::Block::Para(inlines) = &doc.blocks[1] else {
        panic!("expected image paragraph: {:?}", doc.blocks);
    };
    let folio_core::model::Inline::Image(_, _, target) = &inlines[0] else {
        panic!("expected image inline: {inlines:?}");
    };
    assert_eq!(target.url, "images/cover%20image.png");
}

#[test]
fn epub_reads_multiple_subjects_as_a_reversed_metadata_list() {
    let source = include_bytes!("compat/epub/reader/subject-metadata.epub");
    let doc = FormatRegistry::builtins()
        .reader("epub")
        .unwrap()
        .read(source, &FormatOptions::default(), &mut context())
        .unwrap();

    assert_eq!(
        doc.metadata["subject"],
        folio_core::model::MetaValue::List(vec![
            folio_core::model::MetaValue::Inlines(vec![folio_core::model::Inline::Str(
                "second topic".into(),
            )]),
            folio_core::model::MetaValue::Inlines(vec![folio_core::model::Inline::Str(
                "alpha topic".into(),
            )]),
        ])
    );
}

#[test]
fn epub_rejects_container_without_rootfile() {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("META-INF/container.xml", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"<container/>").unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let err = FormatRegistry::builtins()
        .reader("epub")
        .unwrap()
        .read(&bytes, &FormatOptions::default(), &mut context())
        .unwrap_err();
    assert!(err.to_string().contains("no rootfile"));
}
