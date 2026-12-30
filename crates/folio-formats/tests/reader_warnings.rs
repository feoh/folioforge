//! What a reader leaves out, it names in a warning.
use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::package::write_deterministic;
use folio_formats::registry::{FormatOptions, FormatRegistry};
use std::collections::BTreeMap;

fn warnings(format: &str, source: &[u8]) -> Vec<String> {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    FormatRegistry::builtins()
        .reader(format)
        .unwrap()
        .read(source, &FormatOptions::default(), &mut context)
        .unwrap();
    context
        .take_warnings()
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn each_reference_to_a_missing_note_is_reported_at_the_first_place() {
    let link = r##"<a role="doc-noteref" href="#gone">1</a>"##;
    let found = warnings(
        "html",
        format!("<p>Ebb{link} and flood{link}</p>").as_bytes(),
    );
    // Pandoc 3.14 gives the place of the first one twice as well.
    let warning = "Reference not found for 'gone' at input line 1 column 7";
    assert_eq!(found, [warning, warning]);
}

#[test]
fn a_reference_outside_the_main_part_is_reported_but_not_one_inside_an_end_note() {
    let link = |id: &str| format!(r##"<a role="doc-noteref" href="#{id}">1</a>"##);
    let page = format!(
        "<p>{}</p><main><p>{}{}</p></main>\
         <section role=\"doc-endnotes\"><ol><li id=\"n\">{}</li></ol></section>",
        link("gone"),
        link("n"),
        link("lost"),
        link("other")
    );
    let found = warnings("html", page.as_bytes());
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].contains("'gone' at input line 1 column 4"));
    assert!(found[1].contains("'lost'"));
}

#[test]
fn a_word_field_without_its_text_is_reported() {
    let relationships = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let document = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Sheet </w:t></w:r><w:fldSimple w:instr=" PAGE "><w:r><w:t>7</w:t></w:r></w:fldSimple></w:p></w:body></w:document>"#;
    let members = BTreeMap::from([
        ("_rels/.rels".to_owned(), relationships.as_bytes().to_vec()),
        ("word/document.xml".to_owned(), document.as_bytes().to_vec()),
    ]);
    let found = warnings("docx", &write_deterministic(&members).unwrap());
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("field \"PAGE\" is left out"));
}
