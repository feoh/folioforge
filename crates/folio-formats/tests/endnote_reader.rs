use folio_core::model::{Document, MetaValue};
use folio_formats::{endnote, json};
use std::collections::BTreeMap;

fn refs(document: &Document) -> &[MetaValue] {
    let Some(MetaValue::List(values)) = document.metadata.get("references") else {
        panic!("references metadata missing")
    };
    values
}
fn fields(value: &MetaValue) -> &BTreeMap<String, MetaValue> {
    let MetaValue::Map(fields) = value else {
        panic!("reference is not a map")
    };
    fields
}
fn string<'a>(fields: &'a BTreeMap<String, MetaValue>, key: &str) -> &'a str {
    let Some(MetaValue::String(value)) = fields.get(key) else {
        panic!("{key} is not a string")
    };
    value
}

#[test]
fn reads_records_and_matches_pandoc_314_provenance_fixture() {
    let source = include_bytes!("compat/endnote/reader/two-records.xml");
    let document = endnote::read(source).unwrap();
    let expected = json::decode(include_bytes!(
        "compat/endnote/reader/two-records.expected.json"
    ))
    .unwrap();
    assert_eq!(document, expected);
    let values = refs(&document);
    assert_eq!(values.len(), 2);
    assert_eq!(string(fields(&values[0]), "type"), "article-journal");
    assert_eq!(string(fields(&values[0]), "id"), "alpha-1");
    assert_eq!(string(fields(&values[1]), "type"), "book");
    assert_eq!(string(fields(&values[1]), "id"), "beta-2");
    assert!(!fields(&values[1]).contains_key("issued"));
    assert!(document.metadata.contains_key("nocite"));
}

#[test]
fn rejects_empty_minimal_and_truncated_inputs() {
    assert!(
        endnote::read(b"")
            .unwrap_err()
            .message
            .contains("no root element")
    );
    let minimal = endnote::read(
        b"<xml><records><record><ref-type name=\"Book\">6</ref-type></record></records></xml>",
    )
    .unwrap();
    assert_eq!(refs(&minimal).len(), 1);
    assert_eq!(string(fields(&refs(&minimal)[0]), "id"), "");
    assert!(endnote::read(b"<xml><records><record>").is_err());
    assert!(endnote::read(b"<xml><records></xml></records>").is_err());
}

#[test]
fn closing_tags_must_have_the_namespace_of_their_opening_tag() {
    // Pandoc 3.14 accepts another prefix of the same namespace.
    let same = b"<a:item xmlns:a=\"urn:test\" xmlns:b=\"urn:test\"></b:item>";
    assert!(endnote::read(same).is_ok());
    let other = b"<a:item xmlns:a=\"urn:test\" xmlns:b=\"urn:other\"></b:item>";
    assert!(endnote::read(other).is_err());
}

#[test]
fn decodes_standard_and_numeric_xml_entities() {
    let document = endnote::read(
        b"<xml><records><record><titles><title>quote &quot; amp &amp; smile &#x1F642; letter &#65;</title></titles></record></records></xml>",
    )
    .unwrap();
    let title = fields(&refs(&document)[0]).get("title").unwrap();
    assert_eq!(
        title,
        &MetaValue::Inlines(vec![
            folio_core::model::Inline::Str("quote".into()),
            folio_core::model::Inline::Space,
            folio_core::model::Inline::Str("\"".into()),
            folio_core::model::Inline::Space,
            folio_core::model::Inline::Str("amp".into()),
            folio_core::model::Inline::Space,
            folio_core::model::Inline::Str("&".into()),
            folio_core::model::Inline::Space,
            folio_core::model::Inline::Str("smile".into()),
            folio_core::model::Inline::Space,
            folio_core::model::Inline::Str("🙂".into()),
            folio_core::model::Inline::Space,
            folio_core::model::Inline::Str("letter".into()),
            folio_core::model::Inline::Space,
            folio_core::model::Inline::Str("A".into()),
        ])
    );
}

#[test]
fn rejects_unknown_and_malformed_xml_references() {
    for source in [
        &b"<xml><records><record><titles><title>&unknown;</title></titles></record></records></xml>"[..],
        &b"<xml><records><record><titles><title>&#xZZ;</title></titles></record></records></xml>"[..],
        &b"<xml><records><record><titles><title>&#0;</title></titles></record></records></xml>"[..],
    ] {
        assert!(endnote::read(source).is_err());
    }
}

#[test]
fn built_in_registry_resolves_endnote_xml_reader() {
    let registry = folio_formats::registry::FormatRegistry::builtins();
    assert!(registry.reader("endnotexml").is_ok());
}
