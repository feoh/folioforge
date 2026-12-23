use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColumnSpec, ContentDigest,
    Document, Inline, MediaAsset, MediaReference, Row, Table, TableBody, TableFoot, TableHead,
};
use folio_formats::md::writer::MarkdownWriter;
use folio_formats::registry::{BufferedOutput, ExtensionOverride, FormatOptions, Writer};
use folio_formats::writer::WrapMode;
use folio_formats::{ConversionContext, ResourceOptions};
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

#[test]
fn simple_figures_render_image_content_and_caption_as_markdown_blocks() {
    let document = Document {
        blocks: vec![Block::Figure(
            Attr::empty(),
            Caption {
                short: None,
                long: vec![Block::Plain(vec![Inline::Str("A caption".into())])],
            },
            vec![Block::Plain(vec![Inline::Image(
                Attr {
                    classes: vec!["align-center".into()],
                    ..Attr::empty()
                },
                vec![Inline::Str("Alt text".into())],
                folio_core::model::Target {
                    url: "images/example.png".into(),
                    title: String::new(),
                },
            )])],
        )],
        ..Document::empty()
    };
    let mut output = BufferedOutput::default();
    MarkdownWriter::new("markdown")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap();
    assert_eq!(
        output.main,
        b"![A caption](images/example.png){.align-center alt=\"Alt text\"}\n"
    );
}

#[test]
fn preserved_embedded_image_target_is_not_blocked_by_media_side_table() {
    let logical_path = "embedded/diagram.png";
    let bytes: Arc<[u8]> = Arc::from(b"hello".as_slice());
    let digest = ContentDigest(Sha256::digest(&bytes).into());
    let mut document = Document::empty();
    document
        .media
        .insert(MediaAsset {
            logical_paths: vec![logical_path.into()],
            digest,
            media_type: Some("image/png".into()),
            bytes,
        })
        .unwrap();
    document.media_references.push(MediaReference {
        logical_path: logical_path.into(),
        digest,
    });
    document.blocks.push(Block::Para(vec![Inline::Image(
        Attr::empty(),
        vec![Inline::Str("diagram".into())],
        folio_core::model::Target {
            url: "data:image/png;base64,aGVsbG8=".into(),
            title: String::new(),
        },
    )]));

    let mut output = BufferedOutput::default();
    MarkdownWriter::new("markdown")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap();

    assert_eq!(output.main, b"![diagram](data:image/png;base64,aGVsbG8=)\n");
}

#[test]
fn attributed_inline_code_matches_each_pinned_writer_profile() {
    let document = folio_formats::json::decode(include_bytes!(
        "compat/md/writer/inline-code-attributes-probe.json"
    ))
    .expect("the attributed inline-code probe is valid");
    for format in [
        "markdown",
        "markdown_strict",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_github",
    ] {
        let expected = include_str!(concat!(
            "compat/md/writer/inline-code-attributes-",
            "markdown.md"
        ));
        let expected = match format {
            "markdown" => expected,
            "markdown_strict" => {
                include_str!("compat/md/writer/inline-code-attributes-markdown_strict.md")
            }
            "markdown_mmd" => {
                include_str!("compat/md/writer/inline-code-attributes-markdown_mmd.md")
            }
            "markdown_phpextra" => {
                include_str!("compat/md/writer/inline-code-attributes-markdown_phpextra.md")
            }
            "markdown_github" => {
                include_str!("compat/md/writer/inline-code-attributes-markdown_github.md")
            }
            _ => unreachable!(),
        };
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap_or_else(|error| panic!("{format}: {error}"));
        assert_eq!(String::from_utf8_lossy(&output.main), expected, "{format}");
    }

    let options = FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "inline_code_attributes".into(),
            enabled: false,
        }],
        ..FormatOptions::default()
    };
    let mut output = BufferedOutput::default();
    MarkdownWriter::new("markdown")
        .unwrap()
        .write(&document, &options, &mut context(), &mut output)
        .unwrap();
    assert_eq!(output.main, b"`Open edX Release Notes`\n");
}

#[test]
fn independent_profile_probe_matches_each_pinned_fragment_snapshot() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/md/writer/profile-probe.json"))
            .expect("the independently authored Pandoc JSON probe is valid");

    for format in [
        "markdown",
        "markdown_strict",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_github",
    ] {
        let expected = std::fs::read(format!(
            "{}/tests/compat/md/writer/profile-probe-{format}.md",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("the pinned writer snapshot exists");
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions {
                    wrap: WrapMode::None,
                    ..FormatOptions::default()
                },
                &mut context(),
                &mut output,
            )
            .unwrap_or_else(|error| panic!("{format}: {error}"));
        assert_eq!(
            String::from_utf8_lossy(&output.main),
            String::from_utf8_lossy(&expected),
            "writer profile {format}"
        );
    }
}

#[test]
fn all_five_profiles_render_the_shared_basic_subset() {
    let mut document = Document::empty();
    document.blocks = vec![
        Block::Header(
            2,
            folio_core::model::Attr::empty(),
            vec![Inline::Str("Release checklist".into())],
        ),
        Block::Para(vec![Inline::Str("Ready to ship.".into())]),
    ];
    let expected = b"## Release checklist\n\nReady to ship.\n";
    for format in [
        "markdown",
        "markdown_strict",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_github",
    ] {
        let writer = MarkdownWriter::new(format).expect("known profile");
        let mut output = BufferedOutput::default();
        writer
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap_or_else(|error| panic!("{format}: {error}"));
        assert_eq!(output.main, expected, "writer profile {format}");
    }
    assert!(MarkdownWriter::new("html").is_none());
}

#[test]
fn link_titles_match_pandoc_verbatim_title_output() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![Inline::Link(
        Attr::empty(),
        vec![Inline::Str("reference".into())],
        folio_core::model::Target {
            url: "https://example.test/path".into(),
            title: "quoted \" and slash \\ and\nnext".into(),
        },
    )]));
    let mut output = BufferedOutput::default();
    MarkdownWriter::new("markdown")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap();
    assert_eq!(
        output.main,
        "[reference](https://example.test/path \"quoted \" and slash \\ and\nnext\")\n".as_bytes()
    );
}

#[test]
fn image_titles_match_pandoc_verbatim_title_output() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![Inline::Image(
        Attr::empty(),
        vec![Inline::Str("diagram".into())],
        folio_core::model::Target {
            url: "https://example.test/diagram.png".into(),
            title: "quoted \" and slash \\ and\nnext".into(),
        },
    )]));

    for format in [
        "markdown",
        "markdown_strict",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_github",
    ] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap_or_else(|error| panic!("{format}: {error}"));
        assert_eq!(
            output.main,
            "![diagram](https://example.test/diagram.png \"quoted \" and slash \\ and\nnext\")\n"
                .as_bytes(),
            "{format}"
        );
    }
}

#[test]
fn heading_identifier_fallback_matches_profile_snapshots() {
    let mut document = Document::empty();
    document.blocks.push(Block::Header(
        2,
        Attr {
            identifier: "release-checklist".into(),
            classes: Vec::new(),
            key_values: Vec::new(),
        },
        vec![Inline::Str("Release checklist".into())],
    ));
    for (format, expected) in [
        ("markdown", "## Release checklist\n"),
        ("markdown_strict", "## Release checklist\n"),
        ("markdown_mmd", "## Release checklist\n"),
        (
            "markdown_phpextra",
            "## Release checklist {#release-checklist}\n",
        ),
        ("markdown_github", "## Release checklist\n"),
    ] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, expected.as_bytes(), "{format}");
    }
}

#[test]
fn simple_bullet_lists_render_across_all_profiles() {
    let mut document = Document::empty();
    document.blocks.push(Block::BulletList(vec![
        vec![Block::Plain(vec![Inline::Str("First".into())])],
        vec![Block::Plain(vec![Inline::Str("Second".into())])],
    ]));
    for format in [
        "markdown",
        "markdown_strict",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_github",
    ] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, b"- First\n- Second\n", "{format}");
    }
}

#[test]
fn raw_tex_blocks_follow_each_dialect() {
    let mut document = Document::empty();
    document.blocks.push(Block::HorizontalRule);
    document.blocks.push(Block::RawBlock(
        "latex".into(),
        "\\begin{center}notice\\end{center}".into(),
    ));
    let rule = "-".repeat(72);
    for (format, expected) in [
        ("markdown", "\n\n\\begin{center}notice\\end{center}\n"),
        (
            "markdown_mmd",
            "\n\n```{=latex}\n\\begin{center}notice\\end{center}\n```\n",
        ),
        ("markdown_strict", "\n"),
    ] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(
            String::from_utf8(output.main).unwrap(),
            format!("{rule}{expected}"),
            "{format}"
        );
    }
}

#[test]
fn fenced_div_serializes_identifier_and_key_values() {
    let mut document = Document::empty();
    document.blocks.push(Block::Div(
        Attr {
            identifier: "nav".into(),
            classes: vec!["toctree".into()],
            key_values: vec![("maxdepth".into(), "2".into())],
        },
        vec![Block::Para(vec![Inline::Str("Some child.".into())])],
    ));
    let mut output = BufferedOutput::default();
    MarkdownWriter::new("markdown")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap();
    assert_eq!(
        output.main,
        b"::: {#nav .toctree maxdepth=\"2\"}\nSome child.\n:::\n"
    );
}

#[test]
fn fenced_divs_and_html_div_profiles_follow_the_pinned_probe() {
    let inner = Block::Div(
        folio_core::model::Attr {
            identifier: String::new(),
            classes: vec!["notice-body".into()],
            key_values: Vec::new(),
        },
        vec![Block::Para(vec![Inline::Str(
            "Read before deploying.".into(),
        )])],
    );
    let document = {
        let mut document = Document::empty();
        document.blocks.push(Block::Div(
            folio_core::model::Attr {
                identifier: String::new(),
                classes: vec!["notice".into()],
                key_values: Vec::new(),
            },
            vec![inner],
        ));
        document
    };
    let expected = [
        (
            "markdown",
            ":::: notice\n::: notice-body\nRead before deploying.\n:::\n::::\n",
        ),
        (
            "markdown_mmd",
            "<div class=\"notice\" markdown=\"1\">\n\n<div class=\"notice-body\" markdown=\"1\">\n\nRead before deploying.\n\n</div>\n\n</div>\n",
        ),
        (
            "markdown_phpextra",
            "<div class=\"notice\" markdown=\"1\">\n\n<div class=\"notice-body\" markdown=\"1\">\n\nRead before deploying.\n\n</div>\n\n</div>\n",
        ),
        ("markdown_strict", "Read before deploying.\n"),
        ("markdown_github", "Read before deploying.\n"),
    ];
    for (format, expected) in expected {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, expected.as_bytes(), "{format}");
    }
}

#[test]
fn raw_html_blocks_match_all_five_pinned_profiles() {
    let mut document = Document::empty();
    document.blocks.push(Block::RawBlock(
        "html".into(),
        "<aside>notice</aside>".into(),
    ));
    for format in [
        "markdown",
        "markdown_strict",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_github",
    ] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, b"<aside>notice</aside>\n", "{format}");
    }
}

#[test]
fn raw_html_inlines_match_all_five_profiles() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![
        Inline::Str("Before ".into()),
        Inline::RawInline("html".into(), "<em>raw</em>".into()),
        Inline::Str(" after".into()),
    ]));
    for format in [
        "markdown",
        "markdown_strict",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_github",
    ] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        let expected: &[u8] = match format {
            // `raw_attribute` takes precedence for inlines.
            "markdown" | "markdown_mmd" => b"Before `<em>raw</em>`{=html} after\n",
            _ => b"Before <em>raw</em> after\n",
        };
        assert_eq!(output.main, expected, "{format}");
    }
}

#[test]
fn excessive_block_nesting_fails_with_a_bounded_error() {
    let mut document = Document::empty();
    let mut block = Block::Para(vec![Inline::Str("deep".into())]);
    for _ in 0..514 {
        block = Block::BlockQuote(vec![block]);
    }
    document.blocks.push(block);
    let mut output = BufferedOutput::default();
    let error = MarkdownWriter::new("markdown")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap_err();
    assert!(error.to_string().contains("nesting exceeds"));
}

#[test]
fn pipe_tables_preserve_cells_and_column_alignment_for_supported_profiles() {
    let cell = |text: &str| Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks: vec![Block::Plain(vec![Inline::Str(text.into())])],
    };
    let row = |cells| Row {
        attr: Attr::empty(),
        cells,
    };
    let table = Box::new(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: vec![
            ColumnSpec {
                alignment: Alignment::Left,
                width: None,
            },
            ColumnSpec {
                alignment: Alignment::Center,
                width: None,
            },
        ],
        head: TableHead {
            attr: Attr::empty(),
            rows: vec![row(vec![cell("Check"), cell("Result")])],
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: vec![row(vec![cell("Build"), cell("ready")])],
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    });
    let mut document = Document::empty();
    document.blocks.push(Block::BulletList(vec![vec![
        Block::Plain(vec![Inline::Str("Ship the release".into())]),
        Block::BulletList(vec![vec![
            Block::Plain(vec![Inline::Str("Include this table:".into())]),
            Block::Table(table),
        ]]),
    ]]));

    for format in ["markdown_mmd", "markdown_phpextra", "markdown_github"] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(
            output.main,
            b"- Ship the release\n  - Include this table:\n    | Check | Result |\n    |:------|:------:|\n    | Build | ready  |\n",
            "{format}"
        );
    }
}

#[test]
fn markdown_writer_keeps_a_table_without_a_head_headless() {
    let cell = |text: &str| Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks: vec![Block::Plain(vec![Inline::Str(text.into())])],
    };
    let row = |cells| Row {
        attr: Attr::empty(),
        cells,
    };
    let mut document = Document::empty();
    document.blocks.push(Block::Table(Box::new(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: vec![
            ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            },
            ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            },
        ],
        head: TableHead {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: vec![
                row(vec![cell("Review Date"), cell("Release")]),
                row(vec![cell("2025-07-30"), cell("Verawood")]),
            ],
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    })));
    let mut output = BufferedOutput::default();
    MarkdownWriter::new("markdown")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap();
    assert_eq!(
        output.main,
        b"  ------------- ----------\n  Review Date   Release\n  2025-07-30    Verawood\n  ------------- ----------\n"
    );
}

#[test]
fn citation_fallback_uses_profile_specific_bracket_escaping() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![Inline::Cite(
        vec![Citation {
            id: "doe2024".into(),
            mode: CitationMode::NormalCitation,
            prefix: Vec::new(),
            suffix: vec![Inline::Str("pp. 12-14".into())],
            note_number: 1,
            hash: 0,
        }],
        vec![Inline::Str("[@doe2024, pp. 12-14]".into())],
    )]));

    for (format, expected) in [
        ("markdown", "[@doe2024 pp. 12-14]\n"),
        ("markdown_strict", "\\[@doe2024, pp. 12-14\\]\n"),
        ("markdown_mmd", "\\[@doe2024, pp. 12-14\\]\n"),
        ("markdown_phpextra", "\\[@doe2024, pp. 12-14\\]\n"),
        ("markdown_github", "\\[@doe2024, pp. 12-14\\]\n"),
    ] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, expected.as_bytes(), "{format}");
    }
}

#[test]
fn footnotes_use_profile_specific_references_and_definitions() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![
        Inline::Str("See".into()),
        Inline::Space,
        Inline::Note(vec![Block::Para(vec![Inline::Str("the source.".into())])]),
    ]));

    for (format, expected) in [
        ("markdown", "See [^1]\n\n[^1]: the source.\n"),
        ("markdown_mmd", "See [^1]\n\n[^1]: the source.\n"),
        ("markdown_phpextra", "See [^1]\n\n[^1]: the source.\n"),
        ("markdown_github", "See [^1]\n\n[^1]: the source.\n"),
        ("markdown_strict", "See [1]\n\n[1] the source.\n"),
    ] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, expected.as_bytes(), "{format}");
    }
}

#[test]
fn supported_writer_extension_overrides_are_applied() {
    let mut document = Document::empty();
    document
        .blocks
        .push(Block::Para(vec![Inline::Strikeout(vec![Inline::Str(
            "obsolete".into(),
        )])]));
    let mut output = BufferedOutput::default();
    MarkdownWriter::new("markdown")
        .unwrap()
        .write(
            &document,
            &FormatOptions {
                extensions: vec![ExtensionOverride {
                    name: "strikeout".into(),
                    enabled: false,
                }],
                ..Default::default()
            },
            &mut context(),
            &mut output,
        )
        .unwrap();
    assert_eq!(
        output.main,
        b"<s>obsolete</s>
"
    );

    let mut output = BufferedOutput::default();
    MarkdownWriter::new("markdown_strict")
        .unwrap()
        .write(
            &document,
            &FormatOptions {
                extensions: vec![ExtensionOverride {
                    name: "strikeout".into(),
                    enabled: true,
                }],
                ..Default::default()
            },
            &mut context(),
            &mut output,
        )
        .unwrap();
    assert_eq!(output.main, b"~~obsolete~~\n");

    document.blocks = vec![Block::Para(vec![Inline::RawInline(
        "html".into(),
        "<em>raw</em>".into(),
    )])];
    let mut output = BufferedOutput::default();
    MarkdownWriter::new("markdown")
        .unwrap()
        .write(
            &document,
            &FormatOptions {
                extensions: vec![ExtensionOverride {
                    name: "raw_html".into(),
                    enabled: false,
                }],
                ..Default::default()
            },
            &mut context(),
            &mut output,
        )
        .unwrap();
    assert_eq!(output.main, b"`<em>raw</em>`{=html}\n");
}

#[test]
fn standalone_probe_matches_pinned_markdown_metadata_snapshots() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/md/writer/profile-probe.json"))
            .expect("the independently authored Pandoc JSON probe is valid");
    for format in ["markdown", "markdown_mmd"] {
        let expected = std::fs::read(format!(
            "{}/tests/compat/md/writer/profile-probe-{format}-standalone.md",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("the standalone Pandoc snapshot exists");
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions {
                    standalone: true,
                    wrap: WrapMode::None,
                    ..Default::default()
                },
                &mut context(),
                &mut output,
            )
            .unwrap_or_else(|error| panic!("{format}: {error}"));
        assert_eq!(output.main, expected, "standalone writer profile {format}");
    }
}

#[test]
fn standalone_metadata_matches_markdown_and_multimarkdown_profiles() {
    let mut document = Document::empty();
    document.metadata.insert(
        "title".into(),
        folio_core::model::MetaValue::String("A title".into()),
    );
    document.metadata.insert(
        "author".into(),
        folio_core::model::MetaValue::String("Folioforge".into()),
    );
    for (format, expected) in [
        (
            "markdown",
            "---\nauthor: Folioforge\ntitle: A title\n---\n\n\n",
        ),
        ("markdown_mmd", "author: Folioforge\ntitle: A title\n\n\n"),
        ("markdown_strict", "\n"),
        ("markdown_phpextra", "\n"),
        ("markdown_github", "\n"),
    ] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions {
                    standalone: true,
                    ..Default::default()
                },
                &mut context(),
                &mut output,
            )
            .unwrap_or_else(|error| panic!("{format}: {error}"));
        assert_eq!(output.main, expected.as_bytes(), "{format}");
    }
}
