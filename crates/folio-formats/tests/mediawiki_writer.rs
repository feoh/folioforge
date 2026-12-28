use folio_core::model::Document;
use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

fn render_json(json: &[u8]) -> String {
    let document = folio_formats::json::decode(json).unwrap();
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
        .writer("mediawiki")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn mediawiki_writer_handles_empty_and_minimal_documents() {
    assert_eq!(
        render_json(br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[]}"#),
        "\n"
    );
    assert_eq!(render_json(br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"hello"}]}]}"#), "hello\n");
}

#[test]
fn mediawiki_writer_matches_independently_authored_fixture() {
    assert_eq!(
        render_json(include_bytes!("compat/mediawiki/writer/field-notes.json")),
        include_str!("compat/mediawiki/writer/field-notes.mediawiki")
    );
}

#[test]
fn mediawiki_writer_uses_mixed_list_prefixes_and_keeps_empty_items() {
    let json = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"bullet"}]}],[{"t":"Plain","c":[]}]]},{"t":"OrderedList","c":[[1,{"t":"Decimal"},{"t":"Period"}],[[{"t":"Plain","c":[{"t":"Str","c":"ordered"}]}]]]}]}"#;
    assert_eq!(render_json(json), "* bullet\n*\n\n# ordered\n");
}

#[test]
fn mediawiki_writer_separates_link_markup_and_preserves_template_text() {
    let json = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"before*"},{"t":"Link","c":[["",[],[]],[{"t":"Str","c":"label"}],["Page name","title"]]},{"t":"Str","c":"after_ {{template|value}}"}]}]}"#;
    assert_eq!(
        render_json(json),
        "before*[[Page name|label]]after_ {{template|value}}\n"
    );
}

#[test]
fn mediawiki_writer_renders_external_uri_schemes_and_internal_namespaces() {
    assert_eq!(
        render_json(include_bytes!("compat/mediawiki/writer/uri-schemes.json")),
        "[mailto:help@example.org mail] [ftp://example.org/file ftp] [tel:+1234567 phone] [news:example.org news] [nntp://example.org/group group] [irc://example.org/#help irc] [ssh://example.org/ ssh] [[Category:Help|category]]\n"
    );
}

#[test]
fn mediawiki_writer_removes_leading_slash_from_internal_page_targets() {
    let json = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Link","c":[["",[],[]],[{"t":"Str","c":"dispatch"}],["/staff/dispatch",""]]}]}]}"#;
    assert_eq!(render_json(json), "[[staff/dispatch|dispatch]]\n");
}

#[test]
fn mediawiki_writer_compares_a_label_with_its_page_as_written() {
    let json = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Link","c":[["",[],[]],[{"t":"Str","c":"tide"},{"t":"Space"},{"t":"Space"},{"t":"Str","c":"table"}],["tide table",""]]}]}]}"#;
    assert_eq!(render_json(json), "[[tide table]]\n");
}

#[test]
fn mediawiki_writer_escapes_inline_code_as_html_text() {
    assert_eq!(
        render_json(include_bytes!("compat/mediawiki/writer/code-escaping.json")),
        "literal <code>&lt;tag&gt; &amp; text</code>\n"
    );
}

#[test]
fn mediawiki_writer_preserves_raw_html_as_reference_does() {
    assert_eq!(
        render_json(include_bytes!("compat/mediawiki/writer/raw-html.json")),
        "<b>unsupported</b>\n"
    );
}

#[test]
fn mediawiki_writer_preserves_markdown_html_attributes() {
    assert_eq!(
        render_json(include_bytes!(
            "compat/mediawiki/writer/markdown-attribute.json"
        )),
        include_str!("compat/mediawiki/writer/markdown-attribute.mediawiki")
    );
}

#[test]
fn mediawiki_writer_renders_notes_with_references_section() {
    assert_eq!(
        render_json(include_bytes!("compat/mediawiki/writer/notes.json")),
        "before<ref>Secret note content.</ref>after\n\n<references />\n"
    );
}

#[test]
fn mediawiki_writer_keeps_tables_as_mediawiki_rows() {
    let json = include_bytes!("fixtures/pandoc-3.14-markdown-nested-multiline-table.json");
    let output = render_json(json);
    assert_eq!(
        output,
        concat!(
            "<ul>\n<li><p>table</p>\n{| class=\"wikitable\"\n",
            "|-\n! style=\"text-align: right;\"| A\n! style=\"text-align: right;\"| B\n",
            "|-\n| style=\"text-align: right;\"| a\n| style=\"text-align: right;\"| b\n",
            "|}</li></ul>\n"
        )
    );
}

#[test]
fn mediawiki_writer_supports_template_options() {
    let document = Document::empty();
    let registry = FormatRegistry::builtins();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut options = FormatOptions::default();
    options.template.template = Some(PathBuf::from(
        "tests/compat/templates/templates/variables.plain.template",
    ));
    options.standalone = true;
    let mut output = BufferedOutput::default();
    registry
        .writer("mediawiki")
        .unwrap()
        .write(&document, &options, &mut context, &mut output)
        .unwrap();
    assert_eq!(output.main, b"|||||");
}
