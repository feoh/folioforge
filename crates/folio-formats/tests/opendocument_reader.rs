use folio_core::{
    model::{Block, Inline},
    resource::{ConversionContext, ResourceOptions, ResourceQuotas},
};
use folio_formats::opendocument::OpenDocumentReader;
use folio_formats::registry::{FormatOptions, Reader};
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
const IMAGE_CONTENT: &str = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"><office:automatic-styles/><office:body><office:text><text:p><draw:frame><draw:image xlink:href="Pictures/image.bin"/></draw:frame></text:p></office:text></office:body></office:document-content>"#;

#[test]
fn odt_styles_xml_contributes_shared_style_definitions() {
    let styles = r#"<office:document-styles xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"><office:styles><style:style style:name="PackageBold" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style></office:styles></office:document-styles>"#;
    let content = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:automatic-styles/><office:body><office:text><text:p><text:span xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" text:style-name="PackageBold">package style</text:span></text:p></office:text></office:body></office:document-content>"#;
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
    let empty_content = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"><office:automatic-styles/><office:body><office:text/></office:body></office:document-content>"#;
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
    let xml = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"><office:automatic-styles/><office:body><office:text><text:p><draw:frame><draw:image xlink:href="image.bin"/></draw:frame></text:p></office:text></office:body></office:document-content>"#;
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
    let xml = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"><office:automatic-styles/><office:body><office:text><text:p><draw:frame><draw:image xlink:href="data:image/png;base64,aW1hZ2U="/></draw:frame></text:p></office:text></office:body></office:document-content>"#;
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
    let linked = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"><office:automatic-styles/><office:body><office:text><text:p><text:a xlink:href="https://example.org/map">map</text:a></text:p></office:text></office:body></office:document-content>"#;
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
fn alternate_namespace_prefixes_are_resolved_by_namespace_uri() {
    let xml = r#"<o:document-content xmlns:o="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:t="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><o:automatic-styles/><o:body><o:text><t:p>prefix independent</t:p></o:text></o:body></o:document-content>"#;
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
fn table_headers_cells_and_spans_are_mapped() {
    let xml = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"><office:automatic-styles/><office:body><office:text><table:table><table:table-header-rows><table:table-row><table:table-cell table:number-columns-spanned="2"><text:p>head</text:p></table:table-cell></table:table-row></table:table-header-rows><table:table-rows><table:table-row><table:table-cell table:number-rows-spanned="3"><text:p>body</text:p></table:table-cell></table:table-row></table:table-rows></table:table></office:text></office:body></office:document-content>"#;
    let Block::Table(table) = &read(xml.as_bytes()).blocks[0] else {
        panic!("expected table")
    };
    assert_eq!(table.head.rows.len(), 1);
    assert_eq!(table.head.rows[0].cells[0].column_span, 2);
    assert_eq!(table.bodies[0].body_rows[0].cells[0].row_span, 1);
    assert_eq!(table.bodies[0].body_rows[0].cells.len(), 2);
    assert_eq!(table.columns.len(), 2);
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

/// Flat XML around a style section and a text body.
fn flat(styles: &str, body: &str) -> String {
    format!(
        r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"><office:automatic-styles>{styles}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document>"#
    )
}

fn word(text: &str) -> Inline {
    Inline::Str(text.into())
}

// The expectations below were observed with pinned Pandoc 3.14.

#[test]
fn formatting_is_the_difference_from_the_enclosing_style() {
    let styles = r#"<style:style style:name="I" style:family="text"><style:text-properties fo:font-style="italic"/></style:style><style:style style:name="N" style:family="text"><style:text-properties fo:font-style="normal"/></style:style><style:style style:name="U" style:family="text"><style:text-properties style:text-underline-style="solid"/></style:style><style:style style:name="Child" style:family="text" style:parent-style-name="I"/>"#;
    let body = r#"<text:p><text:span text:style-name="I">a<text:span text:style-name="N">b</text:span><text:span text:style-name="I">c</text:span></text:span> <text:span text:style-name="U">u</text:span><text:span text:style-name="Child">d</text:span></text:p>"#;
    assert_eq!(
        read(flat(styles, body).as_bytes()).blocks,
        vec![Block::Para(vec![
            Inline::Emph(vec![word("a"), Inline::Emph(vec![word("b")]), word("c")]),
            Inline::Space,
            Inline::Emph(vec![word("u")]),
            word("d"),
        ])]
    );
}

#[test]
fn entities_and_spaces_survive_in_text() {
    let body = r#"<text:p>Fish &amp; chips&#x2014;<text:s text:c="2"/>x<text:tab/>y<text:line-break/>z</text:p>"#;
    assert_eq!(
        read(flat("", body).as_bytes()).blocks,
        vec![Block::Para(vec![
            word("Fish"),
            Inline::Space,
            word("&"),
            Inline::Space,
            word("chips\u{2014}"),
            Inline::Space,
            Inline::Space,
            word("x"),
            Inline::Space,
            word("y"),
            Inline::LineBreak,
            word("z"),
        ])]
    );
}

#[test]
fn elements_outside_the_known_namespaces_are_dropped() {
    let xml = r#"<o:document-content xmlns:o="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:t="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:s="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:f="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"><o:automatic-styles><s:style s:name="Bold"><s:text-properties f:font-weight="bold"/></s:style></o:automatic-styles><o:body><o:text><t:p><t:span xmlns:t="urn:invalid">wrong</t:span><t:span t:style-name="Bold">right</t:span></t:p></o:text></o:body></o:document-content>"#;
    assert_eq!(
        read(xml.as_bytes()).blocks,
        vec![Block::Para(vec![Inline::Strong(vec![word("right")])])]
    );
}

#[test]
fn lists_take_numbering_from_their_level_and_can_continue() {
    let styles = r#"<text:list-style style:name="L"><text:list-level-style-number text:level="1" style:num-format="i" style:num-suffix=")"/><text:list-level-style-bullet text:level="2" text:bullet-char="-"/></text:list-style>"#;
    let item = |text: &str| format!("<text:list-item><text:p>{text}</text:p></text:list-item>");
    let body = format!(
        r#"<text:list text:style-name="L"><text:list-item><text:p>a</text:p><text:list>{}</text:list></text:list-item>{}</text:list><text:list text:style-name="L" text:continue-numbering="true">{}</text:list>"#,
        item("n"),
        item("b"),
        item("c")
    );
    let blocks = read(flat(styles, &body).as_bytes()).blocks;
    let attributes = |start| folio_core::model::ListAttributes {
        start,
        style: folio_core::model::ListNumberStyle::LowerRoman,
        delimiter: folio_core::model::ListNumberDelimiter::OneParen,
    };
    let plain = |text: &str| vec![Block::Plain(vec![word(text)])];
    assert_eq!(
        blocks,
        vec![
            Block::OrderedList(
                attributes(1),
                vec![
                    vec![
                        Block::Para(vec![word("a")]),
                        Block::BulletList(vec![plain("n")]),
                    ],
                    plain("b"),
                ],
            ),
            Block::OrderedList(attributes(3), vec![plain("c")]),
        ]
    );
}

#[test]
fn text_box_with_image_and_caption_becomes_a_figure() {
    let body = r#"<text:p><draw:frame><draw:text-box><text:p><draw:frame svg:width="1in"><draw:image xlink:href="a.png"/></draw:frame>Cap</text:p></draw:text-box></draw:frame></text:p>"#;
    let blocks = read(flat("", body).as_bytes()).blocks;
    assert!(matches!(
        blocks.as_slice(),
        [Block::Figure(_, caption, content)]
            if caption.long == [Block::Plain(vec![word("Cap")])]
                && matches!(content.as_slice(), [Block::Plain(inlines)]
                    if matches!(inlines.as_slice(), [Inline::Image(attr, _, _)]
                        if attr.key_values == [("width".to_owned(), "1in".to_owned())]))
    ));
}

#[test]
fn hostile_repetition_and_nesting_are_bounded() {
    let body = r#"<table:table><table:table-row table:number-rows-repeated="4000000000"><table:table-cell table:number-columns-repeated="4000000000"><text:p>x</text:p></table:table-cell></table:table-row></table:table><text:p><text:s text:c="4000000000"/></text:p>"#;
    let blocks = read(flat("", body).as_bytes()).blocks;
    assert_eq!(blocks.len(), 2);
    // Expansion is limited for the whole document, whatever is repeated.
    let huge = "x".repeat(100_000);
    let row = |attributes: &str, cells: &str| {
        format!("<table:table-row {attributes}>{cells}</table:table-row>")
    };
    let cell = |attributes: &str, content: &str| {
        format!("<table:table-cell {attributes}><text:p>{content}</text:p></table:table-cell>")
    };
    let table = |rows: &str| format!("<table:table>{rows}</table:table>");
    let wide = row(
        "",
        &cell(r#"table:number-columns-spanned="4000000000""#, "x"),
    );
    let tall = row(r#"table:number-rows-repeated="4000000000""#, &cell("", "x"));
    let nested = table(&row(
        r#"table:number-rows-repeated="4000000000""#,
        &format!("<table:table-cell>{}</table:table-cell>", table(&tall)),
    ));
    for body in [
        table(&row(
            "",
            &cell(r#"table:number-columns-repeated="4000000000""#, &huge),
        )),
        table(&format!("{wide}{tall}")),
        table(&wide).repeat(200),
        nested,
        format!(
            "<text:p>{}</text:p>",
            r#"<text:s text:c="4000000000"/>"#.repeat(1000)
        ),
        table(&format!(
            "{}{}",
            row(
                "",
                &cell(
                    r#"table:number-columns-spanned="500000" table:number-rows-spanned="4000000000""#,
                    "x"
                )
            ),
            tall
        )),
    ] {
        let mut context = context(ResourceQuotas::default());
        OpenDocumentReader
            .read(
                flat("", &body).as_bytes(),
                &FormatOptions::default(),
                &mut context,
            )
            .unwrap();
        assert_eq!(context.take_warnings().len(), 1);
    }
    let deep = format!(
        "{}{}",
        "<text:section>".repeat(600),
        "</text:section>".repeat(600)
    );
    let error = OpenDocumentReader
        .read(
            flat("", &deep).as_bytes(),
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap_err();
    assert!(error.to_string().contains("nesting"));
}
