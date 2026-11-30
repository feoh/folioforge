use folio_core::model::MetaValue;
use folio_formats::ris;
use std::collections::BTreeMap;

fn references(document: &folio_core::model::Document) -> &[MetaValue] {
    let Some(MetaValue::List(references)) = document.metadata.get("references") else {
        panic!("reader must provide references metadata");
    };
    references
}
fn fields(value: &MetaValue) -> &BTreeMap<String, MetaValue> {
    let MetaValue::Map(fields) = value else {
        panic!("reference must be a metadata map");
    };
    fields
}
fn text<'a>(fields: &'a BTreeMap<String, MetaValue>, name: &str) -> &'a str {
    let Some(MetaValue::String(value)) = fields.get(name) else {
        panic!("{name} must be a string");
    };
    value
}
fn inline_string(fields: &BTreeMap<String, MetaValue>, name: &str) -> String {
    let Some(MetaValue::Inlines(inlines)) = fields.get(name) else {
        panic!("{name} must be inlines");
    };
    inlines
        .iter()
        .map(|inline| match inline {
            folio_core::model::Inline::Str(text) => text.as_str(),
            folio_core::model::Inline::Space => " ",
            other => panic!("unexpected inline {other:?}"),
        })
        .collect()
}

#[test]
fn reads_independently_authored_records_and_keeps_fields_isolated() {
    let source = include_str!("compat/ris/reader/mixed-records.ris");
    let document = ris::read(source).unwrap();
    let references = references(&document);
    assert_eq!(references.len(), 2);
    let first = fields(&references[0]);
    assert_eq!(text(first, "id"), "alpha-1");
    assert_eq!(text(first, "type"), "article-journal");
    assert_eq!(
        inline_string(first, "title"),
        "An independently authored title"
    );
    assert_eq!(
        inline_string(first, "container-title"),
        "Journal of Field Notes"
    );
    assert_eq!(inline_string(first, "page"), "45-59");
    assert_eq!(text(first, "keyword"), "second keyword, first keyword");
    assert!(document.metadata.contains_key("nocite"));
    assert!(first.contains_key("author"));
    assert!(!first.contains_key("publisher"));
    let second = fields(&references[1]);
    assert_eq!(text(second, "id"), "beta-2");
    assert_eq!(text(second, "type"), "book");
    assert_eq!(inline_string(second, "publisher"), "Northwind Press");
    assert!(!second.contains_key("container-title"));
    assert!(!second.contains_key("keyword"));
}

#[test]
fn recovers_at_unexpected_new_record_and_rejects_an_unterminated_final_record() {
    let source = include_str!("compat/ris/reader/recovery.ris");
    let document = ris::read(source).unwrap();
    let references = references(&document);
    assert_eq!(references.len(), 1);
    assert_eq!(
        inline_string(fields(&references[0]), "title"),
        "First unfinished record"
    );
    let expected =
        folio_formats::json::decode(include_bytes!("compat/ris/reader/recovery.expected.json"))
            .unwrap();
    assert_eq!(document, expected);
    assert!(
        ris::read("TY  - JOUR\nID  - partial\nTI  - unfinished\n")
            .unwrap_err()
            .message
            .contains("expected ER")
    );
}

#[test]
fn rejects_fields_without_record_and_blank_lines_inside_record() {
    assert!(
        ris::read("TI  - Orphan\n")
            .unwrap_err()
            .message
            .contains("begin with TY")
    );
    assert!(
        ris::read("TY  - JOUR\nTI  - First\n\nER  -\n")
            .unwrap_err()
            .message
            .contains("blank line")
    );
}
