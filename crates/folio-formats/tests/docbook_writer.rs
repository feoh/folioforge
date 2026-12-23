use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, ListAttributes,
    ListNumberDelimiter, ListNumberStyle, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use folio_core::resource::ConversionContext;
use folio_formats::docbook::writer::{DocBookVersion, DocBookWriter};
use folio_formats::registry::{BufferedOutput, FormatOptions, Writer};

fn render(version: DocBookVersion, document: &Document, standalone: bool) -> String {
    let options = FormatOptions {
        standalone,
        ..Default::default()
    };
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
fn emits_distinct_versioned_roots() {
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
fn registry_default_alias_uses_docbook5_and_docbook4_is_separate() {
    let registry = folio_formats::registry::FormatRegistry::builtins();
    let document = Document::empty();
    let render_registered = |format: &str| {
        let options = FormatOptions {
            standalone: true,
            ..Default::default()
        };
        let mut sink = BufferedOutput::default();
        registry
            .writer(format)
            .unwrap()
            .write(
                &document,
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
    };
    assert_eq!(render_registered("docbook"), render_registered("docbook5"));
    assert!(render_registered("docbook4").contains("<!DOCTYPE article PUBLIC"));
}

#[test]
fn blockquotes_and_divs_render_children_without_generic_wrappers() {
    let document = Document {
        blocks: vec![
            Block::BlockQuote(vec![
                Block::Para(vec![Inline::Str("quoted".into())]),
                Block::CodeBlock(Attr::empty(), "quote code".into()),
                Block::BlockQuote(vec![Block::Para(vec![Inline::Str("nested".into())])]),
            ]),
            Block::Div(
                Attr::empty(),
                vec![Block::Para(vec![Inline::Str("plain div".into())])],
            ),
            Block::Div(
                Attr::empty(),
                vec![
                    Block::Header(1, Attr::empty(), vec![Inline::Str("Div heading".into())]),
                    Block::Para(vec![Inline::Str("section body".into())]),
                ],
            ),
        ],
        ..Document::empty()
    };

    for version in [DocBookVersion::V4, DocBookVersion::V5] {
        let xml = render(version, &document, false);
        assert!(xml.contains("<blockquote>\n"));
        assert!(!xml.contains("<blockquote><para>"));
        assert!(!xml.contains("<para><para>"));
        assert!(xml.contains("<programlisting>\nquote code\n</programlisting>"));
        let plain_div = xml.find("plain div").unwrap();
        let heading_section = xml.find(if version == DocBookVersion::V4 {
            "<sect"
        } else {
            "<section"
        });
        assert!(heading_section.is_some_and(|section| section > plain_div));
        assert!(xml.contains("<title>Div heading</title>"));
        assert!(xml.contains("section body"));
    }
}

#[test]
fn linebreak_paragraphs_use_block_literal_layout_for_nested_inlines() {
    let document = Document {
        blocks: vec![Block::Para(vec![
            Inline::Str("before".into()),
            Inline::Space,
            Inline::Strong(vec![
                Inline::Str("bold".into()),
                Inline::LineBreak,
                Inline::Str("continued".into()),
            ]),
            Inline::Space,
            Inline::Str("after".into()),
        ])],
        ..Document::empty()
    };

    for version in [DocBookVersion::V4, DocBookVersion::V5] {
        let xml = render(version, &document, false);
        assert!(xml.contains(
            "<literallayout>before <emphasis role=\"strong\">bold\ncontinued</emphasis> after</literallayout>"
        ));
        assert!(!xml.contains("<para>"));
        assert!(!xml.contains("<literallayout/>"));
    }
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
                Inline::Link(
                    Attr::empty(),
                    vec![Inline::Str("web".into())],
                    Target {
                        url: "https://example.org".into(),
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
    assert!(v4.contains("<sect1 id=\"root\">\n") && v4.contains("<title>Root</title>"));
    assert!(v4.contains("linkend=\"child\""));
    assert!(v5.contains("xlink\" xml:id=\"root\">\n") && v5.contains("<title>Root</title>"));
    assert!(v5.contains("linkend=\"child\""));
    assert!(v4.contains("<ulink url=\"https://example.org\">web</ulink>"));
    assert!(v5.contains("<link xlink:href=\"https://example.org\">web</link>"));
    assert!(v4.contains("<imagedata fileref=\"plot.png\""));
    assert!(v5.contains("<programlisting>\nx &lt; 1\n</programlisting>"));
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
    assert!(xml.contains("<tgroup cols=\"1\">\n"));
    assert!(xml.contains("<tbody>\n"));
    assert!(xml.contains("<entry>\n"));
    assert!(xml.contains("cell"));
}

#[test]
fn ordered_lists_preserve_numeration_and_nondefault_start() {
    let document = Document {
        blocks: vec![
            Block::OrderedList(
                ListAttributes {
                    start: 3,
                    style: ListNumberStyle::LowerRoman,
                    delimiter: ListNumberDelimiter::Period,
                },
                vec![vec![Block::Plain(vec![Inline::Str("first".into())])]],
            ),
            Block::OrderedList(
                ListAttributes {
                    start: 1,
                    style: ListNumberStyle::DefaultStyle,
                    delimiter: ListNumberDelimiter::DefaultDelim,
                },
                vec![vec![Block::Plain(vec![Inline::Str("second".into())])]],
            ),
        ],
        ..Document::empty()
    };

    for version in [DocBookVersion::V4, DocBookVersion::V5] {
        let xml = render(version, &document, false);
        assert!(xml.contains(
            "<orderedlist numeration=\"lowerroman\" spacing=\"compact\" startingnumber=\"3\">"
        ));
        assert!(xml.contains("<orderedlist spacing=\"compact\">"));
    }
}

#[test]
fn skipped_level_two_heading_opens_matching_docbook_section_structure() {
    let document = Document {
        blocks: vec![Block::Header(
            2,
            Attr::empty(),
            vec![Inline::Str("Level two".into())],
        )],
        ..Document::empty()
    };

    let v4 = render(DocBookVersion::V4, &document, false);
    assert_eq!(
        v4,
        "<sect1>\n  <title>Level two</title>\n  <para>\n  </para>\n</sect1>\n"
    );

    let v5 = render(DocBookVersion::V5, &document, false);
    assert_eq!(
        v5,
        "<section xmlns=\"http://docbook.org/ns/docbook\" xmlns:xlink=\"http://www.w3.org/1999/xlink\">\n  <title>Level two</title>\n  <para>\n  </para>\n</section>\n"
    );
}

#[test]
fn blockquote_headings_are_dropped_without_corrupting_outer_section_state() {
    let document = Document {
        blocks: vec![
            Block::Header(1, Attr::empty(), vec![Inline::Str("Outer".into())]),
            Block::BlockQuote(vec![
                Block::Header(1, Attr::empty(), vec![Inline::Str("Quote".into())]),
                Block::Header(2, Attr::empty(), vec![Inline::Str("Nested quote".into())]),
                Block::Para(vec![Inline::Str("quoted content".into())]),
            ]),
            Block::Para(vec![Inline::Str("outer content".into())]),
        ],
        ..Document::empty()
    };

    for version in [DocBookVersion::V4, DocBookVersion::V5] {
        let xml = render(version, &document, false);
        let quote_close = xml.find("</blockquote>").unwrap();
        assert!(!xml[..quote_close].contains("Quote</title>"));
        assert!(!xml[..quote_close].contains("Nested quote</title>"));
        assert!(xml[..quote_close].contains("<para>\n      quoted content"));
        assert!(xml.find("outer content").unwrap() > quote_close);
        assert!(
            xml[quote_close..].contains(if version == DocBookVersion::V4 {
                "</sect1>"
            } else {
                "</section>"
            })
        );
    }
}

#[test]
fn table_cells_render_supported_inline_formatting_and_linebreaks() {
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
                    blocks: vec![Block::Plain(vec![Inline::Strong(vec![
                        Inline::Str("bold".into()),
                        Inline::LineBreak,
                        Inline::Str("continued".into()),
                    ])])],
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

    for version in [DocBookVersion::V4, DocBookVersion::V5] {
        let xml = render(version, &document, false);
        assert!(xml.contains("<emphasis role=\"strong\">bold\n          continued</emphasis>"));
    }
}

#[test]
fn generated_standalone_docbook_is_well_formed_and_escapes_text_and_attributes() {
    let document = Document {
        metadata: [(
            "title".into(),
            folio_core::model::MetaValue::String("A & <B>".into()),
        )]
        .into_iter()
        .collect(),
        blocks: vec![
            Block::Header(
                1,
                Attr {
                    identifier: "id&<\"'".into(),
                    classes: vec![],
                    key_values: vec![],
                },
                vec![Inline::Str("Title & < >".into())],
            ),
            Block::Para(vec![Inline::Link(
                Attr::empty(),
                vec![Inline::Str("text & < >".into())],
                Target {
                    url: "https://example.org/?a=1&b=\"x\"".into(),
                    title: String::new(),
                },
            )]),
        ],
        ..Document::empty()
    };

    for version in [DocBookVersion::V4, DocBookVersion::V5] {
        let xml = render(version, &document, true);
        let mut reader = quick_xml::Reader::from_str(&xml);
        loop {
            match reader.read_event() {
                Ok(quick_xml::events::Event::Eof) => break,
                Ok(_) => (),
                Err(error) => panic!("invalid DocBook XML: {error}: {xml}"),
            }
        }
        assert!(xml.contains("A &amp; &lt;B&gt;"));
        assert!(xml.contains("text &amp; &lt; &gt;"));
        assert!(xml.contains("&amp;"));
        assert!(xml.contains("&quot;"));
        assert!(xml.contains("&apos;"));
    }
}

#[test]
fn figure_caption_linebreak_and_multiple_blocks_follow_profile_oracles() {
    let document = Document {
        blocks: vec![Block::Figure(
            Attr::empty(),
            Caption {
                short: None,
                long: vec![
                    Block::Plain(vec![
                        Inline::Str("first".into()),
                        Inline::LineBreak,
                        Inline::Str("line".into()),
                    ]),
                    Block::Para(vec![Inline::Str("second".into())]),
                ],
            },
            vec![Block::Para(vec![Inline::Str("figure body".into())])],
        )],
        ..Document::empty()
    };

    assert_eq!(render(DocBookVersion::V4, &document, false), "\n");
    let v5 = render(DocBookVersion::V5, &document, false);
    assert!(v5.contains("<title>first\n  line\n  second</title>"));
    assert!(!v5.contains("<literallayout"));
}

fn one_cell_table(blocks: Vec<Block>) -> Document {
    Document {
        blocks: vec![Block::Table(Box::new(Table {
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
                        blocks,
                    }],
                }],
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: vec![],
            },
        }))],
        ..Document::empty()
    }
}

#[test]
fn table_cells_render_code_and_nested_lists_in_both_profiles() {
    let document = one_cell_table(vec![
        Block::CodeBlock(Attr::empty(), "cell code".into()),
        Block::BulletList(vec![
            vec![Block::Plain(vec![Inline::Str("outer item".into())])],
            vec![Block::BulletList(vec![vec![Block::Plain(vec![
                Inline::Str("nested item".into()),
            ])]])],
        ]),
    ]);

    for version in [DocBookVersion::V4, DocBookVersion::V5] {
        let xml = render(version, &document, false);
        assert!(xml.contains("<programlisting>\ncell code\n</programlisting>"));
        assert!(xml.contains("outer item"));
        assert!(xml.contains("nested item"));
        assert!(xml.contains("<itemizedlist spacing=\"compact\">"));
    }
}

#[test]
fn table_cells_reject_unsupported_blocks_instead_of_dropping_them() {
    let document = one_cell_table(vec![Block::HorizontalRule]);
    for version in [DocBookVersion::V4, DocBookVersion::V5] {
        let options = FormatOptions {
            standalone: false,
            ..FormatOptions::default()
        };
        let mut sink = BufferedOutput::default();
        let error = DocBookWriter(version)
            .write(
                &document,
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
            .unwrap_err();
        assert!(error.message.contains("unsupported block"));
    }
}

#[test]
fn rejects_pathological_section_depth() {
    let document = Document {
        blocks: [1, 513]
            .map(|level| Block::Header(level, Attr::empty(), vec![Inline::Str("deep".into())]))
            .to_vec(),
        ..Document::empty()
    };
    let mut sink = BufferedOutput::default();
    let result = DocBookWriter(DocBookVersion::V5).write(
        &document,
        &FormatOptions::default(),
        &mut ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: folio_core::resource::ResourceQuotas::default(),
            source: None,
        })
        .unwrap(),
        &mut sink,
    );
    assert!(result.unwrap_err().message.contains("512"));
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
