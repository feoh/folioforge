use folio_core::{
    model::{
        Alignment, Attr, Block, Caption, Cell, ContentDigest, Document, Inline, MediaAsset,
        MediaReference, Row, Table, TableBody, TableFoot, TableHead,
    },
    resource::{ConversionContext, ResourceOptions, ResourceQuotas},
};
use folio_formats::{
    odt::OdtWriter,
    registry::{BufferedOutput, FormatOptions, Writer},
};
use sha2::{Digest, Sha256};
use std::{
    io::{Cursor, Read},
    sync::Arc,
};
use zip::{CompressionMethod, ZipArchive};

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::current_dir().unwrap(),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .unwrap()
}

#[test]
fn odt_writer_emits_minimal_package_and_rejects_unsupported_constructs_explicitly() {
    let mut output = BufferedOutput::default();
    OdtWriter
        .write(
            &Document::empty(),
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap();
    let mut archive = ZipArchive::new(Cursor::new(output.main)).unwrap();
    {
        let first_entry = archive.by_index(0).unwrap();
        assert_eq!(first_entry.name(), "mimetype");
        assert_eq!(first_entry.compression(), CompressionMethod::Stored);
    }
    let names: Vec<_> = (0..archive.len())
        .map(|index| archive.by_index(index).unwrap().name().to_owned())
        .collect();
    assert!(names.contains(&"mimetype".to_owned()));
    assert!(names.contains(&"content.xml".to_owned()));
    assert!(names.contains(&"styles.xml".to_owned()));
    assert!(names.contains(&"meta.xml".to_owned()));
    assert!(names.contains(&"META-INF/manifest.xml".to_owned()));
    assert!(names.contains(&"manifest.rdf".to_owned()));
    let mut manifest = String::new();
    archive
        .by_name("META-INF/manifest.xml")
        .unwrap()
        .read_to_string(&mut manifest)
        .unwrap();
    let content_position = manifest.find("full-path=\"content.xml\"").unwrap();
    let rdf_position = manifest.find("full-path=\"manifest.rdf\"").unwrap();
    let styles_position = manifest.find("full-path=\"styles.xml\"").unwrap();
    let metadata_position = manifest.find("full-path=\"meta.xml\"").unwrap();
    assert!(content_position < rdf_position);
    assert!(rdf_position < styles_position);
    assert!(styles_position < metadata_position);
    let mut content = String::new();
    archive
        .by_name("content.xml")
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert!(content.contains("<style:font-face style:name=\"Courier New\""));
    let mut styles = String::new();
    archive
        .by_name("styles.xml")
        .unwrap()
        .read_to_string(&mut styles)
        .unwrap();
    assert!(
        styles.contains("xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\"")
    );
    assert!(styles.contains(
        "xmlns:calcext=\"urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0\""
    ));
    assert!(styles.find("xmlns:fo=").unwrap() < styles.find("xmlns:calcext=").unwrap());
    assert!(styles.contains("office:version=\"1.3\">\n  <office:font-face-decls>\n    <style:font-face style:name=\"Courier New\" svg:font-family=\"&apos;Courier New&apos;\" style:font-family-generic=\"modern\" style:font-pitch=\"fixed\" />\n  </office:font-face-decls>\n  <office:styles>"));
    assert_eq!(styles.matches("<style:font-face ").count(), 1);
    assert!(
        styles.find("<office:font-face-decls>").unwrap() < styles.find("<office:styles>").unwrap()
    );
    let mut metadata = String::new();
    archive
        .by_name("meta.xml")
        .unwrap()
        .read_to_string(&mut metadata)
        .unwrap();
    assert!(metadata.contains("<meta:generator>Pandoc/3.14</meta:generator>"));
    assert!(metadata.contains("<dc:description></dc:description>"));
    assert!(metadata.contains("<meta:creation-date>"));
    assert!(metadata.contains("<dc:date>"));

    let mut unsupported = Document::empty();
    unsupported
        .blocks
        .push(Block::RawBlock("html".into(), "<aside>raw</aside>".into()));
    let mut output = BufferedOutput::default();
    let error = OdtWriter
        .write(
            &unsupported,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unsupported ODT block construct")
    );
}

#[test]
fn odt_reference_styles_merge_with_generated_styles_and_override_conflicts() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![
        Inline::Emph(vec![Inline::Str("emphasis".into())]),
        Inline::Space,
        Inline::Code(Attr::empty(), "inline code".into()),
    ]));
    document.blocks.push(Block::OrderedList(
        folio_core::model::ListAttributes {
            start: 1,
            style: folio_core::model::ListNumberStyle::Decimal,
            delimiter: folio_core::model::ListNumberDelimiter::Period,
        },
        vec![vec![Block::Plain(vec![Inline::Str("list item".into())])]],
    ));
    let options = FormatOptions {
        reference_doc: Some(
            include_bytes!("compat/odt/writer/reference-doc/reference-a.odt").to_vec(),
        ),
        ..FormatOptions::default()
    };
    let mut output = BufferedOutput::default();
    OdtWriter
        .write(&document, &options, &mut context(), &mut output)
        .unwrap();
    let mut archive = ZipArchive::new(Cursor::new(output.main)).unwrap();
    assert!(archive.by_name("manifest.rdf").is_err());
    let mut manifest = String::new();
    archive
        .by_name("META-INF/manifest.xml")
        .unwrap()
        .read_to_string(&mut manifest)
        .unwrap();
    assert!(!manifest.contains("manifest.rdf"));
    assert!(!manifest.contains("full-path=\"meta.xml\""));
    let mut styles = String::new();
    archive
        .by_name("styles.xml")
        .unwrap()
        .read_to_string(&mut styles)
        .unwrap();
    assert!(styles.contains("style:name=\"StandardA\""));
    assert!(styles.contains("<office:styles xmlns:custom=\"urn:example:folioforge:test\">"));
    assert!(styles.contains("custom:mark=\"selected\""));
    let mut xml_reader = quick_xml::Reader::from_str(&styles);
    loop {
        match xml_reader.read_event() {
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(_) => {}
            Err(error) => panic!("merged ODT styles.xml is malformed: {error}"),
        }
    }
    assert!(styles.contains("style:name=\"Code\""));
    assert!(styles.contains("style:name=\"Strong_20_Emphasis\""));
    assert!(styles.contains("style:name=\"ReferenceLayout\""));
    assert!(styles.contains("style:name=\"ReferencePage\""));
    assert!(styles.contains("<text:p>Reference header</text:p>"));
    assert!(styles.contains("ReferenceEmphasisFont"));
    assert_eq!(styles.matches("style:name=\"Emphasis\"").count(), 1);

    let mut content = String::new();
    archive
        .by_name("content.xml")
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert!(content.contains("text:style-name=\"Code\""));
    assert!(content.contains("text:list-style"));
    assert!(content.contains("text:style-name=\"Pandoc_5f_Numbering_5f_1\""));
}

#[test]
fn odt_writer_indents_numbered_list_level_properties() {
    let mut document = Document::empty();
    document.blocks.push(Block::OrderedList(
        folio_core::model::ListAttributes {
            start: 1,
            style: folio_core::model::ListNumberStyle::Decimal,
            delimiter: folio_core::model::ListNumberDelimiter::Period,
        },
        vec![vec![Block::Plain(vec![Inline::Str("item".into())])]],
    ));
    let mut output = BufferedOutput::default();
    OdtWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap();
    let mut archive = ZipArchive::new(Cursor::new(output.main)).unwrap();
    let mut content = String::new();
    archive
        .by_name("content.xml")
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert!(content.contains(
        "<text:list-level-style-number text:level=\"1\" text:style-name=\"Numbering_20_Symbols\""
    ));
    assert!(content.contains("\">\n        <style:list-level-properties"));
    assert!(
        content.contains(
            "text:min-label-distance=\"0.1in\" />\n      </text:list-level-style-number>"
        )
    );
    assert!(content.contains("</text:list-style>\n  </office:automatic-styles>"));
    assert!(content.contains("</office:automatic-styles>\n<office:body>\n<office:text>\n"));
}

#[test]
fn odt_writer_serializes_notes_spans_and_repeated_embedded_images() {
    let bytes: Arc<[u8]> = Arc::from(&b"picture-bytes"[..]);
    let digest = ContentDigest(Sha256::digest(&bytes).into());
    let mut document = Document::empty();
    document
        .media
        .insert(MediaAsset {
            logical_paths: vec!["image.png".into()],
            digest,
            media_type: Some("image/png".into()),
            bytes,
        })
        .unwrap();
    document.media_references.push(MediaReference {
        logical_path: "image.png".into(),
        digest,
    });
    let image = Inline::Image(
        Attr::empty(),
        vec![Inline::Str("alt".into())],
        folio_core::model::Target {
            url: "image.png".into(),
            title: String::new(),
        },
    );
    let span = Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 2,
        blocks: vec![Block::Para(vec![Inline::Str("spanning".into())])],
    };
    let table = Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: vec![],
        },
        columns: vec![],
        head: TableHead {
            attr: Attr::empty(),
            rows: vec![Row {
                attr: Attr::empty(),
                cells: vec![span],
            }],
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: vec![],
            body_rows: vec![],
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: vec![],
        },
    };
    document.blocks = vec![
        Block::Para(vec![
            Inline::Span(
                Attr {
                    identifier: String::new(),
                    classes: vec!["highlight".into()],
                    key_values: vec![],
                },
                vec![Inline::Str("styled".into())],
            ),
            Inline::Space,
            Inline::Note(vec![Block::Para(vec![Inline::Str("note".into())])]),
        ]),
        Block::Table(Box::new(table)),
        Block::Para(vec![image.clone(), Inline::Space, image]),
    ];
    let mut output = BufferedOutput::default();
    OdtWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap();
    let mut archive = ZipArchive::new(Cursor::new(output.main)).unwrap();
    {
        let first = archive.by_index(0).unwrap();
        assert_eq!(first.name(), "mimetype");
        assert_eq!(first.compression(), CompressionMethod::Stored);
    }
    let names: Vec<_> = (0..archive.len())
        .map(|i| archive.by_index(i).unwrap().name().to_owned())
        .collect();
    assert!(names.contains(&"meta.xml".to_owned()));
    assert_eq!(
        names.iter().filter(|n| n.starts_with("Pictures/")).count(),
        1
    );
    let picture = names
        .iter()
        .find(|n| n.starts_with("Pictures/"))
        .unwrap()
        .clone();
    let mut content = String::new();
    archive
        .by_name("content.xml")
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert!(content.contains("styled"));
    assert!(!content.contains("highlight"));
    assert!(content.contains("text:note text:id=\"ftn0\""));
    assert!(content.contains("<text:note-citation>1</text:note-citation>"));
    assert!(content.contains("text:note-body"));
    assert!(content.contains("style:name=\"TableRowCell\""));
    assert!(content.contains("table:name=\"Table1\" table:style-name=\"Table1\""));
    assert!(content.contains("text:style-name=\"Table_20_Contents\""));
    assert!(content.contains("table:number-columns-spanned=\"2\""));
    assert_eq!(
        content
            .matches(&format!("xlink:href=\"{picture}\""))
            .count(),
        2
    );
    let mut media = Vec::new();
    archive
        .by_name(&picture)
        .unwrap()
        .read_to_end(&mut media)
        .unwrap();
    assert_eq!(media, b"picture-bytes");
    let mut manifest = String::new();
    archive
        .by_name("META-INF/manifest.xml")
        .unwrap()
        .read_to_string(&mut manifest)
        .unwrap();
    assert!(manifest.contains(&format!("manifest:full-path=\"{picture}\"")));
    assert!(manifest.contains(
        "manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.text\" manifest:version=\"1.3\""
    ));
}
