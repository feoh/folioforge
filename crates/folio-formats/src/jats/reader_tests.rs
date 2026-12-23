use super::reader::JatsReader;
use crate::registry::Reader;
use crate::registry::{FormatError, FormatOptions};
use crate::xml_tree::MAX_XML_BYTES;
use folio_core::model::{Block, Document, Inline, MathType, MetaValue};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;
fn context() -> ConversionContext {
    ConversionContext::new(folio_core::resource::ResourceOptions {
        input_base: std::env::current_dir().unwrap(),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}
fn read(s: &str) -> Document {
    read_with_options(s, &FormatOptions::default()).unwrap()
}
fn read_with_options(s: &str, options: &FormatOptions) -> Result<Document, FormatError> {
    JatsReader.read(s.as_bytes(), options, &mut context())
}

#[test]
fn tab_options_match_pandoc_314_and_bound_normalization() {
    let source = include_str!("../../tests/compat/jats/reader/tab-options.xml");
    let options_and_snapshots = [
        (FormatOptions::default(), "default"),
        (
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
            "stop-2",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
            "stop-8",
        ),
        (
            FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            "preserve",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                preserve_tabs: false,
                ..FormatOptions::default()
            },
            "preserve-false-stop-8",
        ),
    ];
    let snapshot_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/compat/jats/reader");
    for (options, name) in options_and_snapshots {
        let document = read_with_options(source, &options).unwrap();
        let actual: serde_json::Value =
            serde_json::from_slice(&crate::json::encode(&document).unwrap()).unwrap();
        let expected: serde_json::Value = serde_json::from_slice(
            &std::fs::read(snapshot_dir.join(format!("tab-options.{name}.expected.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(actual, expected, "{name}");
    }
    let source = format!("\u{feff}{}", source.replace('\n', "\r\n"));
    let document = read_with_options(&source, &FormatOptions::default()).unwrap();
    let actual: serde_json::Value =
        serde_json::from_slice(&crate::json::encode(&document).unwrap()).unwrap();
    let expected: serde_json::Value = serde_json::from_slice(
        &std::fs::read(snapshot_dir.join("tab-options.default.expected.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(actual, expected);
    for tab_stop in [Some(0), Some(usize::MAX)] {
        assert!(
            read_with_options(
                "<article><body><preformat>\ta</preformat></body></article>",
                &FormatOptions {
                    tab_stop,
                    ..FormatOptions::default()
                }
            )
            .is_err()
        );
    }
}
fn read_with_limits(s: &str, max_nodes: usize, max_depth: usize) -> Result<Document, FormatError> {
    let mut options = folio_core::resource::ResourceOptions {
        input_base: std::env::current_dir().unwrap(),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    };
    options.quotas.max_nodes = max_nodes;
    options.quotas.max_depth = max_depth;
    JatsReader.read(
        s.as_bytes(),
        &FormatOptions::default(),
        &mut ConversionContext::new(options).unwrap(),
    )
}
#[test]
fn article_front_body_back_metadata_and_refs() {
    let d = read(
        "<article><front><article-meta><title-group><article-title>Paper</article-title></title-group><contrib-group><contrib contrib-type='author'><name><given-names>Ada</given-names><surname>Lovelace</surname></name></contrib></contrib-group><abstract><p>Summary</p></abstract></article-meta></front><body><sec id='s'><title>Intro</title><p>Text <xref ref-type='bibr' rid='r1'>one</xref>.</p></sec></body><back><ref-list><ref id='r1'><mixed-citation>Reference</mixed-citation></ref></ref-list></back></article>",
    );
    assert!(d.metadata.contains_key("title"));
    assert!(d.metadata.contains_key("author"));
    assert!(d.metadata.contains_key("abstract"));
    assert!(d.metadata.contains_key("references"));
    assert!(
        matches!(&d.blocks[1],Block::Para(xs) if xs.iter().any(|x|matches!(x,Inline::Cite(_, _))))
    );
}
#[test]
fn footnote_xref_becomes_an_inline_note() {
    let d = read(
        "<article><body><p>Text<xref ref-type='fn' rid='fn1'>1</xref></p></body><back><fn-group><fn id='fn1'><p>Note text.</p></fn></fn-group></back></article>",
    );
    assert!(matches!(
        &d.blocks[0],
        Block::Para(xs) if matches!(&xs[1], Inline::Note(note) if note == &vec![Block::Para(vec![Inline::Str("Note".into()), Inline::Space, Inline::Str("text.".into())])])
    ));
}

#[test]
fn footnote_xref_expansion_obeys_node_budget() {
    let references = "<xref ref-type='fn' rid='fn1'/>".repeat(8);
    let source = format!(
        "<article><body><p>{references}</p></body><back><fn-group><fn id='fn1'><p><italic><bold><sub>Note</sub></bold></italic></p></fn></fn-group></back></article>"
    );
    let error = read_with_limits(&source, 19, 32).unwrap_err();
    assert_eq!(error.format, "jats");
    assert!(
        error
            .message
            .contains("footnote expansion exceeds the 19 node limit"),
        "unexpected error: {}",
        error.message
    );
}

#[test]
fn bits_book_sections_and_empty_article() {
    let d = read(
        "<book><book-meta><book-title-group><book-title>Book</book-title></book-title-group></book-meta><book-body><book-part><book-part-meta><title-group><title>Part</title></title-group></book-part-meta><body><sec><title>Chapter</title><p>Words</p></sec></body></book-part></book-body></book>",
    );
    assert!(d.blocks.iter().any(|b| matches!(b, Block::Header(2, _, _))));
    assert!(
        matches!(&d.metadata["title"], MetaValue::Inlines(xs) if xs.iter().any(|inline| matches!(inline, Inline::Str(text) if text == "Book")))
    );
    assert!(
        read("<article><front/><body/><back/></article>")
            .blocks
            .is_empty()
    );
}
#[test]
fn figure_and_xref_preserve_ids() {
    let d = read(
        "<article><body><p><xref ref-type='fig' rid='f1'>Figure</xref></p><fig id='f1'><caption><p>Caption</p></caption><graphic xlink:href='f.png'/></fig></body></article>",
    );
    assert!(
        matches!(&d.blocks[0],Block::Para(xs) if matches!(&xs[0],Inline::Link(_,_,t) if t.url=="#f1"))
    );
    assert!(matches!(&d.blocks[1],Block::Figure(a,_,_) if a.identifier=="f1"));
}
#[test]
fn independent_fixture_covers_reader_features() {
    let d = read(include_str!("fixtures/article.xml"));
    assert!(d.metadata.contains_key("author"));
    assert!(d.metadata.contains_key("abstract"));
    assert!(
        d.blocks
            .iter()
            .any(|b| matches!(b, Block::Figure(a, _, _) if a.identifier == "fixture-figure"))
    );
    assert!(d.blocks.iter().any(
        |b| matches!(b, Block::Para(xs) if xs.iter().any(|x| matches!(x, Inline::Cite(_, _))))
    ));
    let paragraph = d
        .blocks
        .iter()
        .find_map(|b| {
            if let Block::Para(xs) = b {
                Some(xs)
            } else {
                None
            }
        })
        .unwrap();
    let emphasis = paragraph
        .iter()
        .position(|x| matches!(x, Inline::Emph(_)))
        .unwrap();
    let figure_link = paragraph
        .iter()
        .position(|x| matches!(x, Inline::Link(_, _, target) if target.url == "#fixture-figure"))
        .unwrap();
    assert!(emphasis < figure_link);
    assert!(matches!(paragraph.get(emphasis + 1), Some(Inline::Space)));
}

#[test]
fn table_and_formula_are_modeled() {
    let d = read(
        "<article><body><table-wrap id='t'><caption><p>Rows</p></caption><table><tbody><tr><td>A</td><td>B</td></tr></tbody></table></table-wrap><disp-formula><tex-math>x</tex-math></disp-formula></body></article>",
    );
    assert!(
        matches!(&d.blocks[0], Block::Div(attr, content) if attr.classes == ["table-wrap"] && matches!(&content[1], Block::Table(t) if t.bodies[0].body_rows[0].cells.len() == 2))
    );
    assert!(
        matches!(&d.blocks[1], Block::Para(xs) if matches!(&xs[0], Inline::Math(MathType::DisplayMath, _)))
    );
}

#[test]
fn decodes_xml_references_and_separates_author_name_parts() {
    let d = read(
        "<article><front><article-meta><contrib-group><contrib contrib-type='author'><name><given-names>Ada</given-names><surname>Lovelace</surname></name></contrib></contrib-group></article-meta></front><body><p>A &amp; B &#x1F600; &#65;</p></body></article>",
    );
    assert!(
        matches!(&d.metadata["author"], MetaValue::List(authors) if matches!(&authors[0], MetaValue::Inlines(xs) if xs == &vec![Inline::Str("Ada".into()), Inline::Space, Inline::Str("Lovelace".into())]))
    );
    assert!(
        matches!(&d.blocks[0], Block::Para(xs) if xs.iter().any(|x| matches!(x, Inline::Str(s) if s == "&")) && xs.iter().any(|x| matches!(x, Inline::Str(s) if s == "😀")) && xs.iter().any(|x| matches!(x, Inline::Str(s) if s == "A")))
    );
}

#[test]
fn resolves_local_and_data_uri_graphics_without_changing_targets() {
    let data_uri = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==";
    let source = format!(
        "<article><body><fig><graphic xlink:href='station.gif'/></fig><p><inline-graphic xlink:href='{data_uri}'/></p></body></article>"
    );
    let fixture_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/compat/jats/reader");
    let fixture_dir = std::fs::canonicalize(fixture_dir).unwrap();
    let mut context = ConversionContext::new(folio_core::resource::ResourceOptions {
        input_base: fixture_dir.clone(),
        allowed_roots: vec![fixture_dir],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let d = JatsReader
        .read(source.as_bytes(), &FormatOptions::default(), &mut context)
        .unwrap();
    let Block::Figure(_, _, content) = &d.blocks[0] else {
        panic!("expected figure")
    };
    assert!(
        matches!(&content[0], Block::Para(xs) if matches!(&xs[0], Inline::Image(_, _, target) if target.url == "station.gif"))
    );
    assert!(
        matches!(&d.blocks[1], Block::Para(xs) if matches!(&xs[0], Inline::Image(_, _, target) if target.url == data_uri))
    );
    let digest = folio_core::model::ContentDigest([
        0x1e, 0x85, 0xec, 0x81, 0xb9, 0x80, 0x0b, 0x4c, 0x44, 0x3d, 0x39, 0xca, 0xca, 0x0d, 0x09,
        0x26, 0x08, 0x9a, 0x3a, 0xc2, 0x01, 0x12, 0x0d, 0xb1, 0xce, 0xb4, 0x5b, 0x93, 0x78, 0x94,
        0x80, 0xb8,
    ]);
    assert_eq!(d.media.len(), 1);
    assert_eq!(d.media_references.len(), 2);
    assert!(
        d.media_references
            .iter()
            .all(|reference| reference.digest == digest)
    );
    let asset = d.media.get(&digest).unwrap();
    assert_eq!(asset.bytes.len(), 34);
    assert!(asset.logical_paths.contains(&"station.gif".to_owned()));
    assert_eq!(context.resource_count(), 1);
    assert_eq!(context.total_bytes(), 34);
}

#[test]
fn missing_denied_and_remote_graphics_do_not_break_the_document() {
    let source = "<article><body><p><inline-graphic xlink:href='missing.gif'/><inline-graphic xlink:href='station.gif'/><inline-graphic xlink:href='https://example.test/x.gif'/></p></body></article>";
    let fixture_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/compat/jats/reader");
    let mut context = ConversionContext::new(folio_core::resource::ResourceOptions {
        input_base: std::fs::canonicalize(fixture_dir).unwrap(),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let d = JatsReader
        .read(source.as_bytes(), &FormatOptions::default(), &mut context)
        .unwrap();
    assert!(
        matches!(&d.blocks[0], Block::Para(xs) if matches!(&xs[0], Inline::Image(_, _, target) if target.url == "missing.gif") && matches!(&xs[1], Inline::Image(_, _, target) if target.url == "station.gif") && matches!(&xs[2], Inline::Image(_, _, target) if target.url == "https://example.test/x.gif"))
    );
    assert!(d.media.is_empty());
    assert!(d.media_references.is_empty());
}

#[test]
fn enforces_xml_size_depth_and_node_limits_before_conversion() {
    assert!(
        JatsReader
            .read(
                &vec![b' '; MAX_XML_BYTES + 1],
                &FormatOptions::default(),
                &mut context()
            )
            .is_err()
    );
    assert!(read_with_limits("<a><b><c/></b></a>", 100, 2).is_err());
    assert!(read_with_limits("<a><b/><c/></a>", 2, 10).is_err());
    assert!(read_with_limits("<a><b><c/></b></a>", 100, 3).is_ok());
    assert!(read_with_limits("<a><b/><c/></a>", 3, 10).is_ok());
}

#[test]
fn tables_have_a_bounded_grid() {
    let table = |columns: usize| {
        let source = format!(
            "<article><body><table-wrap><table><colgroup>{}</colgroup><tbody>{}</tbody></table></table-wrap></body></article>",
            "<col width='1' colwidth='1*'/>".repeat(columns),
            "<tr><td>x</td></tr>".repeat(5000)
        );
        read_with_options(&source, &FormatOptions::default())
    };
    assert!(table(3).is_ok());
    let error = table(801).unwrap_err();
    assert!(error.message.contains("table grid"), "{}", error.message);
}

#[test]
fn quotations_repeat_a_bounded_amount_of_attribution() {
    // Each level is read once as content and once as an attribution.
    let nested = |depth: usize| {
        let source = format!(
            "<article><body>{}x{}</body></article>",
            "<disp-quote><attrib>".repeat(depth),
            "</attrib></disp-quote>".repeat(depth)
        );
        read_with_limits(&source, 200, 100)
    };
    assert!(nested(3).is_ok());
    let error = nested(40).unwrap_err();
    assert!(
        error
            .message
            .contains("attribution exceeds the 200 node limit"),
        "{}",
        error.message
    );
}

#[test]
fn entities_expand_to_a_bounded_amount_of_text() {
    let mut entities = format!("<!ENTITY e0 '{}'>", "x".repeat(1000));
    for level in 1..6 {
        let inner = format!("&e{};", level - 1).repeat(10);
        entities.push_str(&format!("<!ENTITY e{level} '{inner}'>"));
    }
    let read_entity = |name: &str| {
        read_with_options(
            &format!(
                "<!DOCTYPE article [{entities}]><article><body><p>&{name};</p></body></article>"
            ),
            &FormatOptions::default(),
        )
    };
    assert!(read_entity("e2").is_ok());
    let error = read_entity("e5").unwrap_err();
    assert!(
        error.message.contains("entity expansion exceeds the limit"),
        "{}",
        error.message
    );
}

#[test]
fn entities_declared_in_the_document_expand_and_others_fail() {
    let entities = "<!DOCTYPE article [<!ENTITY alpha '&#x03B1;'><!ENTITY nested 'A&alpha;B'>]>";
    let d = read(&format!(
        "{entities}<article><body><p>&nested;</p></body></article>"
    ));
    assert_eq!(
        d.blocks,
        [Block::Para(vec![Inline::Str("A\u{3b1}B".into())])]
    );
    let source = format!("{entities}<article><body><p>&other;</p></body></article>");
    let error = read_with_options(&source, &FormatOptions::default()).unwrap_err();
    assert_eq!(error.format, "jats");
    assert!(error.message.contains("entity"));
}

#[test]
fn bibliography_content_matches_pandocs_id_only_boundary() {
    let d = read(
        "<article><back><ref-list><ref id='r1'><mixed-citation>Smith <italic>Title</italic>. 2020</mixed-citation></ref></ref-list></back></article>",
    );
    assert_eq!(
        d.metadata["references"],
        MetaValue::List(vec![MetaValue::Map(BTreeMap::from([(
            "id".into(),
            MetaValue::String("r1".into())
        )]))])
    );
}

#[test]
fn rejects_truncated_xml() {
    assert!(
        JatsReader
            .read(b"<article>", &FormatOptions::default(), &mut context())
            .is_err()
    );
}

#[test]
fn footnotes_repeat_a_bounded_amount_of_text() {
    let source = format!(
        "<article><body><p>{}</p></body><back><fn-group><fn id='n'><p>{}</p></fn></fn-group></back></article>",
        "<xref ref-type='fn' rid='n'/>".repeat(100),
        "x".repeat(1_000_000)
    );
    let error = read_with_options(&source, &FormatOptions::default()).unwrap_err();
    assert!(error.message.contains("byte limit"), "{}", error.message);
}
