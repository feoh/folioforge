use base64::{Engine, engine::general_purpose::STANDARD};
use folio_core::{
    model::{Attr, Block, Document, Inline, Target},
    resource::{ConversionContext, ResourceOptions, ResourceQuotas},
};
use folio_formats::registry::{BufferedOutput, FormatOptions, Reader, Writer};
use folio_formats::{
    odt::OdtWriter,
    opendocument::{FodtWriter, OpenDocumentReader, emit_content},
};
use sha2::{Digest, Sha256};
use std::{fs, io::Cursor};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const CONTENT: &str = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"><office:automatic-styles><style:style style:name="BoldStyle"><style:text-properties fo:font-weight="bold"/></style:style><style:style style:name="ItalicStyle"><style:text-properties fo:font-style="italic"/></style:style></office:automatic-styles><office:body><office:text><text:p><text:span text:style-name="BoldStyle">bold</text:span><text:span text:style-name="ItalicStyle">italic</text:span><text:span text:style-name="Missing">plain</text:span></text:p></office:text></office:body></office:document-content>"#;

fn context(quotas: ResourceQuotas) -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::current_dir().unwrap(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas,
        source: None,
    })
    .unwrap()
}
fn read(xml: &[u8]) -> folio_core::model::Document {
    OpenDocumentReader
        .read(
            xml,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap()
}
fn odt_package(manifest: &str, content: &str, media: &[u8]) -> Vec<u8> {
    odt_package_with_styles(
        manifest,
        content,
        media,
        "<office:document-styles xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\"><office:styles/></office:document-styles>",
    )
}
fn odt_package_with_styles(manifest: &str, content: &str, media: &[u8], styles: &str) -> Vec<u8> {
    let cursor = Cursor::new(Vec::new());
    let mut zip = ZipWriter::new(cursor);
    let stored = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    let compressed = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());
    zip.start_file("mimetype", stored).unwrap();
    use std::io::Write;
    zip.write_all(b"application/vnd.oasis.opendocument.text")
        .unwrap();
    for (name, bytes) in [
        ("META-INF/manifest.xml", manifest.as_bytes()),
        ("content.xml", content.as_bytes()),
        ("styles.xml", styles.as_bytes()),
        ("Pictures/image.bin", media),
    ] {
        zip.start_file(name, compressed).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
const MANIFEST: &str = r#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/><manifest:file-entry manifest:full-path="Pictures/image.bin" manifest:media-type="application/octet-stream"/></manifest:manifest>"#;
const IMAGE_CONTENT: &str = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"><office:body><office:text><text:p><draw:frame><draw:image xlink:href="Pictures/image.bin"/></draw:frame></text:p></office:text></office:body></office:document-content>"#;

#[test]
fn odt_styles_xml_contributes_shared_style_definitions() {
    let styles = r#"<office:document-styles xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"><office:styles><style:style style:name="PackageBold" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style></office:styles></office:document-styles>"#;
    let content = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:text><text:p><text:span xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" text:style-name="PackageBold">package style</text:span></text:p></office:text></office:body></office:document-content>"#;
    let package = odt_package_with_styles(MANIFEST, content, b"pixels", styles);
    let document = OpenDocumentReader
        .read(
            &package,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap();
    assert!(
        matches!(
            &document.blocks[0],
            Block::Para(inlines) if matches!(&inlines[0], Inline::Strong(children) if children == &[Inline::Str("package".into()), Inline::Space, Inline::Str("style".into())])
        ),
        "actual: {:?}",
        document.blocks
    );
}

#[test]
fn odt_manifest_registers_only_referenced_media_without_filesystem_access() {
    let manifest = MANIFEST.replace(
        "</manifest:manifest>",
        "<manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/><manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/></manifest:manifest>",
    );
    let package = odt_package(&manifest, IMAGE_CONTENT, b"pixels");
    let document = OpenDocumentReader
        .read(
            &package,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap();
    assert_eq!(document.media_references.len(), 1);
    assert_eq!(document.media.len(), 1);
    assert_eq!(
        document.media_references[0].logical_path,
        "Pictures/image.bin"
    );
    assert!(matches!(
        &document.blocks[0],
        Block::Para(inlines) if matches!(&inlines[0], Inline::Image(_, _, target) if target.url == "Pictures/image.bin")
    ));
}

#[test]
fn odt_repeated_picture_references_share_one_hashed_asset() {
    let content = IMAGE_CONTENT.replace(
        "</text:p>",
        "<draw:frame><draw:image xlink:href=\"Pictures/image.bin\"/></draw:frame></text:p>",
    );
    let package = odt_package(MANIFEST, &content, b"pixels");
    let document = OpenDocumentReader
        .read(
            &package,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap();

    assert_eq!(document.media.len(), 1);
    assert_eq!(document.media_references.len(), 2);
    assert_eq!(
        document.media_references[0].logical_path,
        "Pictures/image.bin"
    );
    assert_eq!(
        document.media_references[1].logical_path,
        "Pictures/image.bin"
    );
    assert_eq!(
        document.media_references[0].digest,
        document.media_references[1].digest
    );
    let asset = document
        .media
        .get(&document.media_references[0].digest)
        .expect("referenced image bytes are stored");
    assert_eq!(asset.bytes.as_ref(), b"pixels");
    assert_eq!(
        asset.digest,
        folio_core::model::ContentDigest(Sha256::digest(b"pixels").into())
    );
}

#[test]
fn odt_minimal_empty_document_reads_and_truncated_packages_fail() {
    let empty_content = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"><office:body><office:text/></office:body></office:document-content>"#;
    let package = odt_package(MANIFEST, empty_content, b"");
    let document = OpenDocumentReader
        .read(
            &package,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap();
    assert!(document.blocks.is_empty());
    assert!(document.media.is_empty());
    assert!(document.media_references.is_empty());

    let truncated = &package[..package.len() - 8];
    assert!(
        OpenDocumentReader
            .read(
                truncated,
                &FormatOptions::default(),
                &mut context(ResourceQuotas::default()),
            )
            .is_err()
    );

    let malformed = odt_package(MANIFEST, "<office:document-content>", b"");
    assert!(
        OpenDocumentReader
            .read(
                &malformed,
                &FormatOptions::default(),
                &mut context(ResourceQuotas::default()),
            )
            .is_err()
    );
}

#[test]
fn odt_unmanifested_relative_images_do_not_fall_back_to_filesystem() {
    let directory = std::env::temp_dir().join(format!(
        "folioforge-opendocument-package-image-{}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("unlisted.bin"), b"outside package").unwrap();
    let content = IMAGE_CONTENT.replace("Pictures/image.bin", "unlisted.bin");
    let package = odt_package(MANIFEST, &content, b"pixels");
    let mut conversion = ConversionContext::new(ResourceOptions {
        input_base: directory.clone(),
        allowed_roots: vec![directory.clone()],
        search_paths: Vec::new(),
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let document = OpenDocumentReader
        .read(&package, &FormatOptions::default(), &mut conversion)
        .unwrap();
    assert!(document.media_references.is_empty());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn odt_manifest_rejects_traversal_and_context_resource_size_excess() {
    let traversal = MANIFEST.replace("Pictures/image.bin", "../outside.bin");
    let package = odt_package(&traversal, IMAGE_CONTENT, b"pixels");
    let error = OpenDocumentReader
        .read(
            &package,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap_err();
    assert!(error.to_string().contains("unsafe package member name"));

    let package = odt_package(MANIFEST, IMAGE_CONTENT, b"pixels");
    let quotas = ResourceQuotas {
        max_resource_bytes: 2,
        ..ResourceQuotas::default()
    };
    let error = OpenDocumentReader
        .read(&package, &FormatOptions::default(), &mut context(quotas))
        .unwrap_err();
    assert!(error.to_string().contains("resource byte limit"));
}

#[test]
fn fodt_local_images_require_an_explicit_allowed_root() {
    let directory = std::env::temp_dir().join(format!(
        "folioforge-opendocument-image-{}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("image.bin"), b"pixels").unwrap();
    let xml = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"><office:body><office:text><text:p><draw:frame><draw:image xlink:href="image.bin"/></draw:frame></text:p></office:text></office:body></office:document-content>"#;
    let mut conversion = ConversionContext::new(ResourceOptions {
        input_base: directory.clone(),
        allowed_roots: vec![directory.clone()],
        search_paths: Vec::new(),
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let document = OpenDocumentReader
        .read(xml.as_bytes(), &FormatOptions::default(), &mut conversion)
        .unwrap();
    assert_eq!(document.media_references.len(), 1);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn fodt_data_images_are_registered_through_conversion_context() {
    let xml = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"><office:body><office:text><text:p><draw:frame><draw:image xlink:href="data:image/png;base64,aW1hZ2U="/></draw:frame></text:p></office:text></office:body></office:document-content>"#;
    let document = OpenDocumentReader
        .read(
            xml.as_bytes(),
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap();
    assert_eq!(document.media_references.len(), 1);
}

#[test]
fn fodt_embedded_binary_image_registers_exact_media_bytes() {
    let document = OpenDocumentReader
        .read(
            include_bytes!("../../../tests/compat/flatodf/reader/embedded-image.fodt"),
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap();
    assert_eq!(document.media_references.len(), 1);
    let reference = &document.media_references[0];
    assert_eq!(reference.logical_path, "Pictures/image1.png");
    let asset = document.media.get(&reference.digest).unwrap();
    assert_eq!(asset.media_type.as_deref(), Some("image/png"));
    assert_eq!(
        format!("{:x}", Sha256::digest(asset.bytes.as_ref())),
        "9fa1e2e06c89da2a74e1ade84d8cf583d642351086b0d06f644d879a985b5bd1"
    );
}

#[test]
fn fodt_ignores_malformed_binary_image_outside_office_text() {
    let xml = include_str!("../../../tests/compat/flatodf/reader/embedded-image.fodt")
        .replace(
            "<office:automatic-styles/>",
            "<office:meta><draw:image><office:binary-data>not-base64!</office:binary-data></draw:image></office:meta><office:automatic-styles/>",
        );
    let document = OpenDocumentReader
        .read(
            xml.as_bytes(),
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap();
    assert_eq!(document.media_references.len(), 1);
    let reference = &document.media_references[0];
    assert_eq!(reference.logical_path, "Pictures/image1.png");
    let asset = document.media.get(&reference.digest).unwrap();
    assert_eq!(asset.media_type.as_deref(), Some("image/png"));
    assert_eq!(
        format!("{:x}", Sha256::digest(asset.bytes.as_ref())),
        "9fa1e2e06c89da2a74e1ade84d8cf583d642351086b0d06f644d879a985b5bd1"
    );
}

#[test]
fn text_links_read_xlink_href_in_fodt_and_odt() {
    let linked = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"><office:body><office:text><text:p><text:a xlink:href="https://example.org/map">map</text:a></text:p></office:text></office:body></office:document-content>"#;
    let expected = vec![Block::Para(vec![Inline::Link(
        folio_core::model::Attr::empty(),
        vec![Inline::Str("map".into())],
        folio_core::model::Target {
            url: "https://example.org/map".into(),
            title: String::new(),
        },
    )])];
    assert_eq!(read(linked.as_bytes()).blocks, expected);
    let packaged = odt_package(MANIFEST, linked, b"");
    assert_eq!(
        OpenDocumentReader
            .read(
                &packaged,
                &FormatOptions::default(),
                &mut context(ResourceQuotas::default())
            )
            .unwrap()
            .blocks,
        expected
    );
}

#[test]
fn styles_are_resolved_and_missing_styles_fall_back_to_plain_text() {
    let doc = read(CONTENT.as_bytes());
    let Block::Para(inlines) = &doc.blocks[0] else {
        panic!("expected paragraph")
    };
    assert!(
        matches!(&inlines[0], Inline::Strong(children) if children == &[Inline::Str("bold".into())]),
        "actual: {:?}",
        inlines
    );
    assert!(
        matches!(&inlines[1], Inline::Emph(children) if children == &[Inline::Str("italic".into())])
    );
    assert!(matches!(&inlines[2], Inline::Str(text) if text == "plain"));
}

#[test]
fn fodt_writer_emits_well_formed_flat_xml_with_shared_content_mapping() {
    let mut document = read(CONTENT.as_bytes());
    document.blocks = vec![
        Block::Header(
            2,
            folio_core::model::Attr::empty(),
            vec![Inline::Strong(vec![Inline::Str("styled".into())])],
        ),
        Block::BulletList(vec![
            vec![Block::Plain(vec![Inline::Str("outer".into())])],
            vec![
                Block::Plain(vec![Inline::Str("parent".into())]),
                Block::BulletList(vec![vec![Block::Plain(vec![Inline::Str("nested".into())])]]),
            ],
        ]),
    ];

    let mut output = BufferedOutput::default();
    FodtWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
            &mut output,
        )
        .unwrap();

    let xml = String::from_utf8(output.main).unwrap();
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    assert!(xml.contains("<office:document "));
    assert!(xml.contains("xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\""));
    assert!(xml.contains("office:version=\"1.3\""));
    assert!(xml.contains("xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\""));
    assert!(xml.contains(
        "xmlns:calcext=\"urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0\""
    ));
    assert!(xml.contains("xmlns:xhtml=\"http://www.w3.org/1999/xhtml\""));
    assert!(
        xml.contains("<text:h text:outline-level=\"2\"><text:span text:style-name=\"Bold\">styled")
    );
    assert!(xml.matches("<text:list>").count() == 2);
    assert!(xml.contains("nested"));
    let roundtrip = read(xml.as_bytes());
    assert!(matches!(
        roundtrip.blocks.first(),
        Some(Block::Header(2, _, _))
    ));
    let Some(Block::BulletList(items)) = roundtrip.blocks.get(1) else {
        panic!("expected an outer bullet list");
    };
    assert_eq!(items.len(), 2);
    assert!(matches!(
        items.get(1).and_then(|item| item.get(1)),
        Some(Block::BulletList(nested))
            if nested.len() == 1
                && nested[0].len() == 1
                && matches!(&nested[0][0], Block::Plain(inlines) if inlines == &[Inline::Str("nested".into())])
    ));
}

#[test]
fn fodt_writer_embeds_base64_data_images_with_their_mime_type() {
    const PNG_BYTES: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x04, 0x00, 0x00, 0x00, 0xb5,
        0x1c, 0x0c, 0x02, 0x00, 0x00, 0x00, 0x0b, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xfc,
        0xff, 0x1f, 0x00, 0x03, 0x03, 0x02, 0x00, 0xef, 0xa3, 0xf3, 0xc7, 0x00, 0x00, 0x00, 0x00,
        0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    assert!(PNG_BYTES.starts_with(b"\x89PNG\r\n\x1a\n"));
    let encoded_png = STANDARD.encode(PNG_BYTES);
    let image = |attr| {
        Inline::Image(
            attr,
            Vec::new(),
            Target {
                url: format!("data:image/png;base64,{encoded_png}"),
                title: String::new(),
            },
        )
    };
    let png_2x3 = STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC56t6BAAAAEElEQVR4nGP4z8DwHwrRGACefAv15H/GNAAAAABJRU5ErkJggg==")
        .unwrap();
    assert_eq!(png_2x3.len(), 73);
    let image_2x3 = |attr| {
        Inline::Image(
            attr,
            Vec::new(),
            Target {
                url: format!("data:image/png;base64,{}", STANDARD.encode(&png_2x3)),
                title: String::new(),
            },
        )
    };
    let mut sized = Attr::empty();
    sized.key_values = vec![
        ("width".into(), "2in".into()),
        ("height".into(), "3in".into()),
    ];
    let mut one_sided = Attr::empty();
    one_sided.key_values = vec![("width".into(), "10pt".into())];
    let mut document = Document::empty();
    document.blocks = vec![Block::Para(vec![
        image(Attr::empty()),
        image(sized),
        image(Attr::empty()),
        image_2x3(Attr::empty()),
        image_2x3(one_sided),
    ])];

    let mut output = BufferedOutput::default();
    FodtWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
            &mut output,
        )
        .unwrap();

    let xml = String::from_utf8(output.main).unwrap();
    for (name, width, height) in [
        ("img1", "1.0pt", "1.0pt"),
        ("img2", "2in", "3in"),
        ("img3", "1.0pt", "1.0pt"),
        ("img4", "2.0pt", "3.0pt"),
        ("img5", "0.13889in", "0.20833333333333334in"),
    ] {
        let frame = format!(
            "<draw:frame draw:name=\"{name}\" text:anchor-type=\"as-char\" svg:width=\"{width}\" svg:height=\"{height}\"><draw:image draw:mime-type=\"image/png\"><office:binary-data>"
        );
        assert!(xml.contains(&frame), "missing structural frame {name}");
    }
    assert_eq!(xml.matches("draw:name=\"img").count(), 5);
    assert_eq!(xml.matches("<office:binary-data>").count(), 5);
    assert!(!xml.contains("xlink:href=\"data:image/png"));
    let encoded_body = xml
        .split("<office:binary-data>")
        .nth(1)
        .unwrap()
        .split("</office:binary-data>")
        .next()
        .unwrap();
    assert_eq!(
        encoded_body.lines().map(str::len).collect::<Vec<_>>(),
        vec![76, 16]
    );
    assert_eq!(encoded_body.lines().collect::<String>(), encoded_png);

    let quotas = ResourceQuotas {
        max_resource_bytes: 1,
        ..ResourceQuotas::default()
    };
    let mut rejected = BufferedOutput::default();
    let result = FodtWriter.write(
        &document,
        &FormatOptions::default(),
        &mut context(quotas),
        &mut rejected,
    );
    assert!(
        result.is_err(),
        "oversized embedded image must be quota rejected"
    );
}

#[test]
fn fodt_writer_rejects_malformed_png_dimensions_and_preserves_tiny_lengths() {
    let valid_png = STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC56t6BAAAAEElEQVR4nGP4z8DwHwrRGACefAv15H/GNAAAAABJRU5ErkJggg==")
        .unwrap();
    let mut bad_ihdr_length = valid_png.clone();
    bad_ihdr_length[11] = 12;
    let mut oversized_width = valid_png.clone();
    oversized_width[16..20].copy_from_slice(&0x8000_0000_u32.to_be_bytes());
    let mut oversized_height = valid_png;
    oversized_height[20..24].copy_from_slice(&0x8000_0000_u32.to_be_bytes());

    let image = |bytes: &[u8], attr: Attr| {
        Inline::Image(
            attr,
            Vec::new(),
            Target {
                url: format!("data:image/png;base64,{}", STANDARD.encode(bytes)),
                title: String::new(),
            },
        )
    };
    let mut tiny_width = Attr::empty();
    tiny_width.key_values = vec![("width".into(), "0.000001pt".into())];
    let mut document = Document::empty();
    document.blocks = vec![Block::Para(vec![
        image(&bad_ihdr_length, Attr::empty()),
        image(&oversized_width, Attr::empty()),
        image(&oversized_height, Attr::empty()),
        image(
            &STANDARD
                .decode("iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC56t6BAAAAEElEQVR4nGP4z8DwHwrRGACefAv15H/GNAAAAABJRU5ErkJggg==")
                .unwrap(),
            tiny_width,
        ),
    ])];

    let mut output = BufferedOutput::default();
    FodtWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
            &mut output,
        )
        .unwrap();
    let xml = String::from_utf8(output.main).unwrap();
    for name in ["img1", "img2", "img3"] {
        let fallback = format!(
            "<draw:frame draw:name=\"{name}\" text:anchor-type=\"as-char\" svg:width=\"1.0pt\" svg:height=\"1.0pt\">"
        );
        assert!(
            xml.contains(&fallback),
            "malformed PNG {name} did not use fallback"
        );
    }
    assert!(xml.contains("svg:width=\"1.3888888888888889e-8in\""));
    assert!(xml.contains("svg:height=\"2.0833333333333335e-8in\""));
}

#[test]
fn fodt_writer_matches_pinned_pandoc_314_opening_tag() {
    let mut output = BufferedOutput::default();
    FodtWriter
        .write(
            &Document::empty(),
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
            &mut output,
        )
        .unwrap();

    let xml = String::from_utf8(output.main).unwrap();
    let start = xml.find("<office:document ").unwrap();
    let end = xml[start..].find('>').unwrap() + start + 1;
    let expected = include_str!("compat/fodt/writer/pandoc-3.14-opening-tag.txt")
        .strip_suffix('\n')
        .unwrap();
    assert_eq!(
        &xml[start..end],
        expected,
        "FODT opening root tag differs from the pinned Pandoc 3.14 profile"
    );
}

#[test]
fn fodt_writer_emits_code_block_lines_as_escaped_preformatted_paragraphs() {
    let mut document = Document::empty();
    document.blocks = vec![Block::CodeBlock(
        Attr::empty(),
        "first line\nsecond <line>\n".into(),
    )];
    let mut output = BufferedOutput::default();
    FodtWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
            &mut output,
        )
        .unwrap();

    let xml = String::from_utf8(output.main).unwrap();
    assert!(xml.contains(
        "<text:p text:style-name=\"Preformatted_20_Text\">first line</text:p><text:p text:style-name=\"Preformatted_20_Text\">second &lt;line&gt;</text:p>"
    ));
    assert_eq!(
        xml.matches("text:style-name=\"Preformatted_20_Text\"")
            .count(),
        2
    );
}

#[test]
fn odt_writer_emits_a_valid_package_with_first_stored_mimetype() {
    let document = read(CONTENT.as_bytes());
    let mut output = BufferedOutput::default();
    OdtWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
            &mut output,
        )
        .unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(output.main.clone())).unwrap();
    let mimetype = zip.by_index(0).unwrap();
    assert_eq!(mimetype.name(), "mimetype");
    assert_eq!(mimetype.compression(), CompressionMethod::Stored);
    let roundtrip = OpenDocumentReader
        .read(
            &output.main,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap();
    assert_eq!(roundtrip.blocks, document.blocks);
}

#[test]
fn odt_writer_packages_referenced_document_media_and_manifest_entry() {
    let directory = std::env::temp_dir().join(format!(
        "folioforge-opendocument-writer-image-{}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("image.bin"), b"image").unwrap();
    let xml = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"><office:body><office:text><text:p><draw:frame><draw:image xlink:href="image.bin"/></draw:frame></text:p></office:text></office:body></office:document-content>"#;
    let mut conversion = ConversionContext::new(ResourceOptions {
        input_base: directory.clone(),
        allowed_roots: vec![directory.clone()],
        search_paths: Vec::new(),
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let document = OpenDocumentReader
        .read(xml.as_bytes(), &FormatOptions::default(), &mut conversion)
        .unwrap();
    let mut output = BufferedOutput::default();
    OdtWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
            &mut output,
        )
        .unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(output.main)).unwrap();
    let mut content = String::new();
    use std::io::Read;
    zip.by_name("content.xml")
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    let href = content
        .split("xlink:href=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let mut image = Vec::new();
    zip.by_name(href).unwrap().read_to_end(&mut image).unwrap();
    assert_eq!(image, b"image");
    let mut manifest = String::new();
    zip.by_name("META-INF/manifest.xml")
        .unwrap()
        .read_to_string(&mut manifest)
        .unwrap();
    assert!(manifest.contains(&format!("manifest:full-path=\"{href}\"")));
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn fodt_rejects_list_numbering_metadata_while_odt_emits_list_style() {
    use folio_formats::opendocument::FodtWriter;
    let mut document = read(CONTENT.as_bytes());
    document.blocks = vec![Block::OrderedList(
        folio_core::model::ListAttributes {
            start: 4,
            style: folio_core::model::ListNumberStyle::LowerRoman,
            delimiter: folio_core::model::ListNumberDelimiter::OneParen,
        },
        vec![vec![Block::Plain(vec![Inline::Str("four".into())])]],
    )];
    let mut flat = BufferedOutput::default();
    assert!(
        FodtWriter
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(ResourceQuotas::default()),
                &mut flat
            )
            .unwrap_err()
            .to_string()
            .contains("ordered-list numbering metadata")
    );
    let mut output = BufferedOutput::default();
    OdtWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
            &mut output,
        )
        .unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(output.main)).unwrap();
    let mut content = String::new();
    use std::io::Read;
    zip.by_name("content.xml")
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert!(content.contains(
        "<text:list text:style-name=\"Pandoc_5f_Numbering_5f_1\" text:start-value=\"4\">"
    ));
    assert!(content.contains("style:num-format=\"i\""));
    assert!(content.contains("text:start-value=\"4\""));
    assert!(content.contains("style:num-suffix=\")\""));
}

#[test]
fn fodt_rejects_ordered_lists_nested_in_notes() {
    use folio_formats::opendocument::FodtWriter;
    let mut document = read(CONTENT.as_bytes());
    document.blocks = vec![Block::Para(vec![Inline::Note(vec![Block::OrderedList(
        folio_core::model::ListAttributes {
            start: 1,
            style: folio_core::model::ListNumberStyle::Decimal,
            delimiter: folio_core::model::ListNumberDelimiter::Period,
        },
        vec![vec![Block::Plain(vec![Inline::Str("nested".into())])]],
    )])])];
    let mut output = BufferedOutput::default();
    assert!(
        FodtWriter
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(ResourceQuotas::default()),
                &mut output
            )
            .unwrap_err()
            .to_string()
            .contains("ordered-list numbering metadata")
    );
}

#[test]
fn same_office_text_subtree_maps_in_flat_and_odt_wrappers() {
    let doc = read(CONTENT.as_bytes());
    let subtree = r#"<office:text xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><text:p>same</text:p></office:text>"#;
    let flat = format!(
        r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body>{subtree}</office:body></office:document-content>"#
    );
    let wrapped = read(flat.as_bytes());
    assert_eq!(doc.blocks.len(), 1);
    assert_eq!(
        wrapped.blocks,
        vec![Block::Para(vec![Inline::Str("same".into())])]
    );
    assert!(emit_content(&wrapped).contains("same"));
}

#[test]
fn alternate_namespace_prefixes_are_resolved_by_namespace_uri() {
    let xml = r#"<o:document-content xmlns:o="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:t="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><o:body><o:text><t:p>prefix independent</t:p></o:text></o:body></o:document-content>"#;
    assert_eq!(
        read(xml.as_bytes()).blocks,
        vec![Block::Para(vec![
            Inline::Str("prefix".into()),
            Inline::Space,
            Inline::Str("independent".into()),
        ])]
    );
}

#[test]
fn namespace_prefix_rebindings_do_not_escape_their_element_scope() {
    let xml = r#"<o:document-content xmlns:o="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:t="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:s="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:f="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"><o:automatic-styles><s:style s:name="Bold"><s:text-properties f:font-weight="bold"/></s:style></o:automatic-styles><o:body><o:text><t:p><t:span xmlns:t="urn:invalid">wrong namespace</t:span><t:span t:style-name="Bold">right namespace</t:span></t:p></o:text></o:body></o:document-content>"#;
    assert!(matches!(
        &read(xml.as_bytes()).blocks[0],
        Block::Para(inlines)
            if matches!(&inlines[0], Inline::Str(text) if text == "wrong")
                && matches!(&inlines[3], Inline::Strong(children) if children.len() == 3)
    ));
}

#[test]
fn automatic_style_inheritance_resolves_parent_formatting() {
    let xml = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"><office:automatic-styles><style:style style:name="Parent" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style><style:style style:name="Child" style:family="text" style:parent-style-name="Parent"/></office:automatic-styles><office:body><office:text><text:p><text:span text:style-name="Child">inherited</text:span></text:p></office:text></office:body></office:document-content>"#;
    assert!(matches!(
        &read(xml.as_bytes()).blocks[0],
        Block::Para(inlines) if matches!(&inlines[0], Inline::Strong(children) if children == &[Inline::Str("inherited".into())])
    ));
}

#[test]
fn list_styles_define_numbering_format_and_start_value() {
    let xml = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"><office:automatic-styles><text:list-style style:name="roman"><text:list-level-style-number text:level="1" style:num-format="i" style:num-suffix=")"/></text:list-style></office:automatic-styles><office:body><office:text><text:list text:style-name="roman" text:start-value="4"><text:list-item><text:p>four</text:p></text:list-item></text:list></office:text></office:body></office:document-content>"#;
    assert!(matches!(
        &read(xml.as_bytes()).blocks[0],
        Block::OrderedList(attributes, items)
            if attributes.start == 4
                && attributes.style == folio_core::model::ListNumberStyle::LowerRoman
                && attributes.delimiter == folio_core::model::ListNumberDelimiter::OneParen
                && items.len() == 1
    ));
}

#[test]
fn table_headers_cells_and_spans_are_mapped() {
    let xml = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"><office:body><office:text><table:table><table:table-header-rows><table:table-row><table:table-cell table:number-columns-spanned="2"><text:p>head</text:p></table:table-cell></table:table-row></table:table-header-rows><table:table-rows><table:table-row><table:table-cell table:number-rows-spanned="3"><text:p>body</text:p></table:table-cell></table:table-row></table:table-rows></table:table></office:text></office:body></office:document-content>"#;
    let Block::Table(table) = &read(xml.as_bytes()).blocks[0] else {
        panic!("expected table")
    };
    assert_eq!(table.head.rows.len(), 1);
    assert_eq!(table.head.rows[0].cells[0].column_span, 2);
    assert_eq!(table.bodies[0].body_rows[0].cells[0].row_span, 3);
}

#[test]
fn fodt_minimal_empty_document_and_truncated_xml_probe() {
    let minimal = OpenDocumentReader
        .read(
            include_bytes!("../../../tests/compat/flatodf/reader/minimal.fodt"),
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap();
    assert!(minimal.blocks.is_empty());

    let truncated = OpenDocumentReader
        .read(
            include_bytes!("../../../tests/compat/flatodf/reader/truncated.fodt"),
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap_err();
    assert!(truncated.to_string().contains("XML"), "{truncated}");
}
