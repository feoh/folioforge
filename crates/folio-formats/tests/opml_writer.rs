use folio_core::model::Document;
use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry, Writer};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

fn render(document: &Document, options: &FormatOptions) -> String {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    folio_formats::opml::OpmlWriter
        .write(document, options, &mut context, &mut output)
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn opml_reader_and_writer_are_registered_directionally() {
    let registry = FormatRegistry::builtins();
    assert!(registry.writer("opml").is_ok());
    assert!(registry.reader("opml").is_ok());
}

#[test]
fn opml_writer_matches_pinned_real_world_outline_probe() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/opml/writer/independent-probe.json"))
            .unwrap();
    assert_eq!(
        render(&document, &FormatOptions::default()),
        include_str!("compat/opml/writer/independent-probe.expected.opml")
    );
    assert_eq!(
        render(
            &document,
            &FormatOptions {
                standalone: true,
                ..FormatOptions::default()
            }
        ),
        include_str!("compat/opml/writer/independent-probe.standalone.expected.opml")
    );
}

#[test]
fn opml_writer_clamps_heading_levels_without_existing_outline_parents() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/opml/writer/heading-level-gaps.json"))
            .unwrap();
    assert_eq!(
        render(&document, &FormatOptions::default()),
        include_str!("compat/opml/writer/heading-level-gaps.expected.opml")
    );
}

#[test]
fn opml_writer_drops_documents_without_headings_and_standalone_wraps_head_and_body() {
    let document = folio_formats::json::decode(
        br#"{"pandoc-api-version":[1,23,1,2],"meta":{"title":{"t":"MetaString","c":"No heading"}},"blocks":[{"t":"Para","c":[{"t":"Str","c":"Body text"}]}]}"#,
    )
    .unwrap();
    assert_eq!(render(&document, &FormatOptions::default()), "\n");
    assert_eq!(
        render(
            &document,
            &FormatOptions {
                standalone: true,
                ..FormatOptions::default()
            }
        ),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head>\n    <title>No heading</title>\n    <dateModified></dateModified>\n    <ownerName></ownerName>\n  </head>\n  <body>\n\n  </body>\n</opml>\n"
    );
}
