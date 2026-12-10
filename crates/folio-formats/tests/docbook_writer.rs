use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, Row, Table, TableBody,
    TableFoot, TableHead, Target,
};
use folio_core::resource::ConversionContext;
use folio_formats::docbook::writer::{DocBookVersion, DocBookWriter};
use folio_formats::registry::{BufferedOutput, FormatOptions, Writer};

fn render(version: DocBookVersion, document: &Document, standalone: bool) -> String {
    let mut options = FormatOptions::default();
    options.standalone = standalone;
    let mut sink = BufferedOutput::default();
    DocBookWriter(version)
        .write(
            document,
            &options,
            &mut ConversionContext::new(folio_core::resource::ResourceOptions {
                input_base: std::env::temp_dir(),
                allowed_roots: vec![],
                search_paths: vec![],
                quotas: folio_core::resource::ResourceQuotas::default(),
                source: None,
            })
            .unwrap(),
            &mut sink,
        )
        .unwrap();
    String::from_utf8(sink.main).unwrap()
}

#[test]
fn emits_versioned_roots_and_default_alias_matches_docbook4() {
    let document = Document::empty();
    let v4 = render(DocBookVersion::V4, &document, true);
    let v5 = render(DocBookVersion::V5, &document, true);
    assert!(v4.contains("<!DOCTYPE article") && v4.contains("<article>"));
    assert!(!v4.contains("xmlns=\"http://docbook.org/ns/docbook\""));
    assert!(
        v5.contains("xmlns=\"http://docbook.org/ns/docbook\"") && v5.contains("version=\"5.0\"")
    );
}

#[test]
fn writes_hierarchy_ids_links_media_and_programlisting() {
    let document = Document {
        blocks: vec![
            Block::Header(
                1,
                Attr {
                    identifier: "root".into(),
                    classes: vec![],
                    key_values: vec![],
                },
                vec![Inline::Str("Root".into())],
            ),
            Block::Header(
                2,
                Attr {
                    identifier: "child".into(),
                    classes: vec![],
                    key_values: vec![],
                },
                vec![Inline::Str("Child".into())],
            ),
            Block::Para(vec![
                Inline::Link(
                    Attr::empty(),
                    vec![Inline::Str("go".into())],
                    Target {
                        url: "#child".into(),
                        title: String::new(),
                    },
                ),
                Inline::Space,
                Inline::Image(
                    Attr::empty(),
                    vec![Inline::Str("plot".into())],
                    Target {
                        url: "plot.png".into(),
                        title: String::new(),
                    },
                ),
            ]),
            Block::CodeBlock(Attr::empty(), "x < 1".into()),
        ],
        ..Document::empty()
    };
    let v4 = render(DocBookVersion::V4, &document, false);
    let v5 = render(DocBookVersion::V5, &document, false);
    assert!(v4.contains("<section id=\"root\"><title>Root") && v4.contains("linkend=\"child\""));
    assert!(
        v5.contains("<section xml:id=\"root\"><title>Root") && v5.contains("linkend=\"child\"")
    );
    assert!(v4.contains("<imagedata fileref=\"plot.png\""));
    assert!(v5.contains("<programlisting>x &lt; 1</programlisting>"));
}

#[test]
fn emits_table_as_cals_tgroup_rows_and_entries() {
    let table = Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: vec![],
        },
        columns: vec![ColumnSpec {
            alignment: Alignment::Default,
            width: None,
        }],
        head: TableHead {
            attr: Attr::empty(),
            rows: vec![],
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: vec![],
            body_rows: vec![Row {
                attr: Attr::empty(),
                cells: vec![Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: 1,
                    column_span: 1,
                    blocks: vec![Block::Plain(vec![Inline::Str("cell".into())])],
                }],
            }],
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: vec![],
        },
    };
    let document = Document {
        blocks: vec![Block::Table(Box::new(table))],
        ..Document::empty()
    };
    let xml = render(DocBookVersion::V5, &document, false);
    assert!(xml.contains("<tgroup cols=\"1\"><tbody><row><entry><para>cell</para>"));
}

#[test]
fn empty_fragment_is_empty_and_unsupported_raw_format_is_omitted() {
    let empty = Document::empty();
    assert_eq!(render(DocBookVersion::V4, &empty, false), "");
    let document = Document {
        blocks: vec![Block::RawBlock(
            "html".into(),
            "<aside>not DocBook</aside>".into(),
        )],
        ..Document::empty()
    };
    assert_eq!(render(DocBookVersion::V4, &document, false), "");
}
