use folio_core::model::Document;
use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

fn render(document: &Document) -> String {
    let registry = FormatRegistry::builtins();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    registry
        .writer("xwiki")
        .unwrap()
        .write(
            document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn xwiki_writer_handles_empty_and_minimal_documents() {
    assert_eq!(render(&Document::empty()), "\n");
    let doc = folio_formats::json::decode(br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"hello"}]}]}"#).unwrap();
    assert_eq!(render(&doc), "hello\n");
}

#[test]
fn xwiki_hand_probes_cover_balanced_headings_lists_and_link_target_separation() {
    let doc = folio_formats::json::decode(br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Header","c":[2,["",[],[]],[{"t":"Str","c":"Heading ="}]]},{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"outer"},{"t":"Space"},{"t":"Str","c":"literal *markup*"},{"t":"Space"},{"t":"Link","c":[["",[],[]],[{"t":"Str","c":"label *name*"}],["Page|Name","title"]]}]},{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"nested"}]}]]}],[{"t":"Plain","c":[]}]]}]}"#).unwrap();
    assert_eq!(
        render(&doc),
        "== Heading ~= ==\n\n*. outer literal ~*markup~* [[label ~*name~*>>Page|Name]]\n**. nested\n*. \n"
    );
}

#[test]
fn xwiki_verbatim_code_preserves_markup_characters() {
    let doc = folio_formats::json::decode(br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"CodeBlock","c":[["",[],[]],"*literal* {{not markup}}"]}]}"#).unwrap();
    assert_eq!(
        render(&doc),
        "{{code}}\n*literal* {{not markup}}\n{{/code}}\n"
    );
}

#[test]
fn xwiki_table_marks_only_header_cells_as_headers() {
    let bytes = include_bytes!("compat/xwiki/writer/table-header.json");
    let doc = folio_formats::json::decode(bytes).unwrap();
    assert_eq!(render(&doc), "|=Heading\n|Cell\n");
}

#[test]
fn xwiki_writer_drops_raw_html_like_the_reference_writer() {
    let doc = folio_formats::json::decode(br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"RawBlock","c":["html","<b>unsupported</b>"]}]}"#).unwrap();
    assert_eq!(render(&doc), "\n");
}

#[test]
fn xwiki_inline_notes_are_rendered_as_footnotes() {
    let doc = folio_formats::json::decode(br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"before"},{"t":"Space"},{"t":"Note","c":[{"t":"Para","c":[{"t":"Str","c":"note"}]}]},{"t":"Space"},{"t":"Str","c":"after"}]}]}"#).unwrap();
    assert_eq!(render(&doc), "before {{footnote}}note{{/footnote}} after\n");
}

#[test]
fn xwiki_real_world_fixture_matches_hand_authored_expected_outcome() {
    let bytes = include_bytes!("compat/xwiki/writer/field-notes.json");
    let doc = folio_formats::json::decode(bytes).unwrap();
    assert_eq!(
        render(&doc),
        "= Field Notes =\n\nThe old bridge crosses the //north fork//. Follow the [[marked trail>>Trail|Marker]] at dawn.\n\n*. Pack water\n*. Bring a map\n"
    );
}
