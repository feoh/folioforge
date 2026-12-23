use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry, Writer};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

fn render(document: &folio_core::model::Document, standalone: bool) -> String {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    folio_formats::tei::TeiWriter
        .write(
            document,
            &FormatOptions {
                standalone,
                ..Default::default()
            },
            &mut context,
            &mut output,
        )
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn tei_writer_fragment_is_a_line_end_for_empty_document() {
    assert_eq!(render(&folio_core::model::Document::empty(), false), "\n");
}

#[test]
fn tei_writer_standalone_has_tei_namespace_header_and_empty_body() {
    let output = render(&folio_core::model::Document::empty(), true);
    assert!(output.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>"));
    assert!(output.contains("<TEI xmlns=\"http://www.tei-c.org/ns/1.0\">"));
    assert!(output.contains("<teiHeader>"));
    assert!(output.ends_with("</TEI>\n"));
}

#[test]
fn tei_writer_handles_independent_field_notes_fixture() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/tei/writer/field-notes.json")).unwrap();
    let output = render(&document, true);
    assert!(output.contains("<TEI xmlns=\"http://www.tei-c.org/ns/1.0\" xml:lang=\"zh\">"));
    assert!(output.contains("<title>Field Notes &amp; Observations</title>"));
    assert!(output.contains("<author>Mina Chen</author>"));
    assert!(output.contains("<div type=\"level1\" xml:id=\"arrival\">\n  <head>抵达</head>"));
    assert!(output.contains("<ref target=\"#arrival\">arrival</ref>"));
    assert!(output.contains("<note>\n    <p>Recorded at dawn.</p>\n  </note>"));
    assert!(output.contains("<graphic url=\"specimen.png\" xml:id=\"specimen\" />"));
}

#[test]
fn tei_writer_matches_reference_omission_for_non_tei_raw_xml() {
    let document = folio_formats::json::decode(br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"RawBlock","c":["html","<aside>discard</aside>"]}]}"#).unwrap();
    assert_eq!(render(&document, true).matches("<aside>").count(), 0);
}

#[test]
fn tei_writer_accepts_east_asian_line_break_extension_overrides() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/tei/writer/field-notes.json")).unwrap();
    let render_with_extension = |enabled| {
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: PathBuf::from("."),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let mut output = BufferedOutput::default();
        folio_formats::tei::TeiWriter
            .write(
                &document,
                &FormatOptions {
                    extensions: vec![folio_formats::registry::ExtensionOverride {
                        name: "east_asian_line_breaks".into(),
                        enabled,
                    }],
                    standalone: true,
                    ..Default::default()
                },
                &mut context,
                &mut output,
            )
            .unwrap();
        output.main
    };
    assert_eq!(render_with_extension(false), render_with_extension(true));
}

#[test]
fn tei_writer_closes_nested_sections_with_real_newlines() {
    let document = folio_formats::json::decode(
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Header","c":[1,["a",[],[]],[{"t":"Str","c":"A"}] ]},{"t":"Header","c":[2,["b",[],[]],[{"t":"Str","c":"B"}] ]},{"t":"Header","c":[1,["c",[],[]],[{"t":"Str","c":"C"}] ]}]}"#,
    )
    .unwrap();
    let output = render(&document, false);
    assert!(output.contains("</div>\n<div type=\"level1\""));
    assert!(!output.contains(r"</div>\n"));
}

#[test]
fn tei_writer_matches_pandoc_table_omissions_for_caption_spans_and_alignment() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/tei/writer/table-caption-spans.json"))
            .unwrap();
    assert_eq!(
        render(&document, false),
        "<table>\n  <row>\n    <cell><p>span</p></cell>\n  </row>\n</table>\n"
    );
}

#[test]
fn tei_writer_drops_xml_10_forbidden_controls_in_text_and_attributes() {
    let document = folio_formats::json::decode(
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"before\u0001after"},{"t":"Link","c":[["id\u0002",[],[]],[{"t":"Str","c":"link"}],["url\u0003",""]]}]}]}"#,
    )
    .unwrap();
    let output = render(&document, false);
    assert!(output.contains("beforeafter"));
    assert!(output.contains("\"url\""));
    assert!(
        !output
            .chars()
            .any(|c| c <= '\u{8}' || ('\u{b}'..='\u{c}').contains(&c))
    );
}

#[test]
fn tei_writer_is_registered_as_output_only() {
    let registry = FormatRegistry::builtins();
    assert!(registry.writer("tei").is_ok());
    assert!(registry.reader("tei").is_err());
}
