use folio_core::model::{Block, Inline};
use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::{
    json,
    registry::{FormatOptions, FormatRegistry},
};
use serde_json::Value;
use std::path::PathBuf;

#[test]
fn opml_reader_matches_independent_pandoc_314_probe() {
    let source = include_bytes!("compat/opml/reader/opml-probe.opml");
    let expected: Value =
        serde_json::from_str(include_str!("compat/opml/reader/opml-probe.expected.json")).unwrap();
    let registry = FormatRegistry::builtins();
    let document = registry
        .reader("opml")
        .unwrap()
        .read(
            source,
            &FormatOptions::default(),
            &mut ConversionContext::new(ResourceOptions {
                input_base: PathBuf::from("."),
                allowed_roots: Vec::new(),
                search_paths: Vec::new(),
                quotas: ResourceQuotas::default(),
                source: None,
            })
            .unwrap(),
        )
        .unwrap();
    let actual: Value = serde_json::from_slice(&json::encode(&document).unwrap()).unwrap();
    assert_eq!(actual, expected);
}

fn read(source: &str) -> Result<folio_core::model::Document, String> {
    FormatRegistry::builtins()
        .reader("opml")
        .unwrap()
        .read(
            source.as_bytes(),
            &FormatOptions::default(),
            &mut ConversionContext::new(ResourceOptions {
                input_base: PathBuf::from("."),
                allowed_roots: Vec::new(),
                search_paths: Vec::new(),
                quotas: ResourceQuotas::default(),
                source: None,
            })
            .unwrap(),
        )
        .map_err(|error| error.message)
}

#[test]
fn opml_reader_rejects_malformed_nesting_without_panicking() {
    assert!(read("<opml><body></opml>").is_err());
    let deeply_nested = format!("{}{}", "<a>".repeat(513), "</a>".repeat(513));
    assert!(read(&deeply_nested).is_err());
}

#[test]
fn titles_are_html_and_notes_are_markdown() {
    let document = read(
        "<opml><body><outline type='link' url='u' text='&lt;b&gt;x&lt;/b&gt; *y*' _note='*z*'/></body></opml>",
    )
    .unwrap();
    let text = |text: &str| Inline::Str(text.into());
    let Block::Header(1, _, title) = &document.blocks[0] else {
        panic!("expected a heading")
    };
    assert!(
        matches!(title.as_slice(), [Inline::Link(_, content, target)] if target.url == "u"
            && *content == [Inline::Strong(vec![text("x")]), Inline::Space, text("*y*")])
    );
    assert_eq!(
        document.blocks[1],
        Block::Para(vec![Inline::Emph(vec![text("z")])])
    );
}
