use super::reader::{Fb2Reader, decode_base64};
use crate::json;
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::Document;
use folio_core::resource::{ConversionContext, ResourceOptions};
use serde_json::Value;

fn read_fixture(name: &str) -> Result<Document, FormatError> {
    read(&std::fs::read(format!("../../tests/fixtures/fb2/{name}.fb2")).unwrap())
}

fn read(source: &[u8]) -> Result<Document, FormatError> {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::path::PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    Fb2Reader.read(source, &FormatOptions::default(), &mut context)
}

#[test]
fn reader_matches_pandoc_oracle_fixtures() {
    for name in ["reader-comprehensive", "reader-minimal", "reader-empty"] {
        let document = read_fixture(name).unwrap();
        let actual: Value = serde_json::from_slice(&json::encode(&document).unwrap()).unwrap();
        let expected: Value = serde_json::from_slice(
            &std::fs::read(format!("../../tests/fixtures/fb2/oracle/{name}.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(actual, expected, "oracle mismatch for {name}");
    }
}

#[test]
fn reader_enforces_input_and_embedded_media_quotas() {
    let options = FormatOptions::default();
    let input_quotas = folio_core::resource::ResourceQuotas {
        max_resource_bytes: 1,
        ..Default::default()
    };
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::path::PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: input_quotas,
        source: None,
    })
    .unwrap();
    assert!(
        Fb2Reader
            .read(b"<FictionBook/>", &options, &mut context)
            .is_err()
    );

    let media_quotas = folio_core::resource::ResourceQuotas {
        max_total_bytes: 1,
        ..Default::default()
    };
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::path::PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: media_quotas,
        source: None,
    })
    .unwrap();
    assert!(
        Fb2Reader
            .read(
                b"<FictionBook><binary id=\"cover\">AQI=</binary></FictionBook>",
                &options,
                &mut context,
            )
            .is_err()
    );
}

#[test]
fn base64_decoder_rejects_invalid_or_partial_encodings() {
    assert_eq!(decode_base64("iVBORw=="), Some(vec![137, 80, 78, 71]));
    assert_eq!(decode_base64("iV\nBO\tRw=="), Some(vec![137, 80, 78, 71]));
    for invalid in [
        "iVBORw==garbage",
        "iVBORw",
        "iVBORw=",
        "iVBORw==!",
        "-___",
        "iVBORw==\u{000b}",
    ] {
        assert!(decode_base64(invalid).is_none(), "accepted {invalid:?}");
    }
}

#[test]
fn truncated_fb2_is_rejected_and_embedded_resource_is_deduplicated() {
    assert!(read_fixture("reader-truncated").is_err());
    let document = read_fixture("reader-comprehensive").unwrap();
    let asset = document
        .media
        .get(&document.media_references[0].digest)
        .unwrap();
    assert_eq!(asset.logical_paths, vec!["cover-image"]);
    assert_eq!(
        asset.bytes.as_ref(),
        &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 252, 255, 31,
            0, 3, 3, 2, 0, 239, 191, 164, 191, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130
        ]
    );
}

#[test]
fn malformed_documents_are_rejected() {
    for source in [
        "<FictionBook><body></FictionBook></body>",
        "<Other/><FictionBook/>",
        "<FictionBook/><Other/>",
        "",
    ] {
        assert!(read(source.as_bytes()).is_err(), "accepted {source:?}");
    }
    let deep = format!("{}{}", "<a>".repeat(600), "</a>".repeat(600));
    assert!(read(deep.as_bytes()).is_err());
}

#[test]
fn unusable_binaries_do_not_break_the_document() {
    let document = read(
        b"<FictionBook><body><section><p>A &amp; B &#x41;</p></section></body><binary id='../up' content-type='image/png'>AQI=</binary><binary id='bad'>!!!</binary></FictionBook>",
    )
    .unwrap();
    assert!(document.media_references.is_empty());
    assert_eq!(document.blocks.len(), 1);
}

#[test]
fn repeated_note_references_obey_the_node_limit() {
    let mut options = ResourceOptions {
        input_base: std::path::PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    };
    options.quotas.max_nodes = 60;
    let references = "<a l:href='#n' type='note'>1</a>".repeat(18);
    let source = format!(
        "<FictionBook xmlns:l='http://www.w3.org/1999/xlink'><body><section><p>{references}</p></section></body><body name='notes'><section id='n'><p>x</p><p>y</p><p>z</p></section></body></FictionBook>"
    );
    let error = Fb2Reader
        .read(
            source.as_bytes(),
            &FormatOptions::default(),
            &mut ConversionContext::new(options).unwrap(),
        )
        .unwrap_err();
    assert!(
        error.message.contains("note expansion"),
        "{}",
        error.message
    );
}
