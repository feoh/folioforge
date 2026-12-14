use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColumnSpec, Inline, Row, Table,
    TableBody, TableFoot, TableHead,
};
use folio_formats::csl::citeproc;
use folio_formats::json;

fn rendered_text(blocks: &[Block]) -> String {
    fn inline_text(inlines: &[Inline]) -> String {
        inlines
            .iter()
            .map(|inline| match inline {
                Inline::Str(text)
                | Inline::Code(_, text)
                | Inline::Math(_, text)
                | Inline::RawInline(_, text) => text.clone(),
                Inline::Space | Inline::SoftBreak | Inline::LineBreak => " ".into(),
                Inline::Emph(children)
                | Inline::Underline(children)
                | Inline::Strong(children)
                | Inline::Strikeout(children)
                | Inline::Superscript(children)
                | Inline::Subscript(children)
                | Inline::SmallCaps(children)
                | Inline::Quoted(_, children)
                | Inline::Link(_, children, _)
                | Inline::Image(_, children, _)
                | Inline::Span(_, children)
                | Inline::Cite(_, children) => inline_text(children),
                Inline::Note(_) => String::new(),
            })
            .collect()
    }
    let mut paragraphs = Vec::new();
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                paragraphs.push(inline_text(inlines));
            }
            Block::Div(_, children)
            | Block::BlockQuote(children)
            | Block::Figure(_, _, children) => {
                let nested = rendered_text(children);
                if !nested.is_empty() {
                    paragraphs.push(nested);
                }
            }
            _ => {}
        }
    }
    paragraphs.join("\n\n")
}

fn render(style: &str) -> (String, Vec<String>) {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    let report = citeproc::process(&mut document, style).unwrap();
    (rendered_text(&document.blocks), report.warnings)
}

#[test]
fn author_date_matches_pandoc_314_fixture_for_repeats_missing_affixes_and_nocite() {
    let (actual, warnings) = render(include_str!("fixtures/citeproc-author-date.csl"));
    assert_eq!(
        actual,
        include_str!("fixtures/citeproc-author-date.expected.txt").trim_end()
    );
    assert_eq!(
        warnings,
        ["citation key \"missing\" is not present in document references"]
    );
}

#[test]
fn numeric_matches_pandoc_314_fixture_for_repeats_missing_affixes_and_nocite() {
    let (actual, warnings) = render(include_str!("fixtures/citeproc-numeric.csl"));
    assert_eq!(
        actual,
        include_str!("fixtures/citeproc-numeric.expected.txt").trim_end()
    );
    assert_eq!(
        warnings,
        ["citation key \"missing\" is not present in document references"]
    );
}

#[test]
fn citation_number_range_collapse_matches_pandoc_314_oracle() {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-range.json")).unwrap();
    citeproc::process(&mut document, include_str!("fixtures/citeproc-range.csl")).unwrap();
    assert_eq!(
        rendered_text(&document.blocks),
        include_str!("fixtures/citeproc-range.expected.txt").trim_end()
    );
}

#[test]
fn author_date_year_suffix_disambiguation_matches_pandoc_314_oracle() {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-year-suffix.json")).unwrap();
    citeproc::process(
        &mut document,
        include_str!("fixtures/citeproc-year-suffix.csl"),
    )
    .unwrap();
    assert_eq!(
        rendered_text(&document.blocks),
        include_str!("fixtures/citeproc-year-suffix.expected.txt").trim_end()
    );
}

#[test]
fn archived_custom_locale_is_loaded_offline_for_style_default_locale() {
    let (actual, warnings) = render(include_str!("fixtures/citeproc-locale-de.csl"));
    assert!(actual.contains("S. 7"), "{actual}");
    assert!(warnings.iter().any(|warning| warning.contains("missing")));
}

#[test]
fn style_locale_identifier_is_case_normalized_before_offline_lookup() {
    let style = include_str!("fixtures/citeproc-locale-de.csl")
        .replace("default-locale=\"de-DE\"", "default-locale=\"DE-de\"");
    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    citeproc::process(&mut document, &style).unwrap();
    let actual = rendered_text(&document.blocks);
    assert!(actual.contains("S. 7"), "{actual}");
}

#[test]
fn unsupported_or_malformed_locale_is_rejected() {
    let source = include_str!("fixtures/citeproc-author-date.csl");
    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    let unsupported = source.replacen(
        "class=\"in-text\"",
        "class=\"in-text\" default-locale=\"zz-ZZ\"",
        1,
    );
    let error = citeproc::process(&mut document, &unsupported).unwrap_err();
    assert!(error.contains("unsupported CSL locale \"zz-ZZ\""));

    let malformed = source.replacen(
        "class=\"in-text\"",
        "class=\"in-text\" default-locale=\"de--DE\"",
        1,
    );
    let error = citeproc::process(&mut document, &malformed).unwrap_err();
    assert!(error.contains("malformed CSL locale identifier \"de--DE\""));
}

#[test]
fn split_page_locator_suffix_is_supported() {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    document.blocks.push(Block::Para(vec![Inline::Cite(
        vec![Citation {
            id: "alpha".into(),
            mode: CitationMode::NormalCitation,
            prefix: Vec::new(),
            suffix: vec![
                Inline::Str("p.".into()),
                Inline::Space,
                Inline::Str("7".into()),
            ],
            note_number: 10,
            hash: 0,
        }],
        vec![Inline::Str("@alpha".into())],
    )]));

    citeproc::process(
        &mut document,
        include_str!("fixtures/citeproc-author-date.csl"),
    )
    .unwrap();
    let rendered = document.blocks.iter().rev().find_map(|block| match block {
        Block::Para(inlines) => Some(inlines),
        _ => None,
    });
    assert!(matches!(
        rendered,
        Some(inlines)
            if matches!(inlines.as_slice(), [Inline::Str(text)] if text.contains("Doe") && text.contains('7'))
    ));
}

#[test]
fn suppress_author_retains_page_locator_in_author_date_style() {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    document.blocks.push(Block::Para(vec![Inline::Cite(
        vec![Citation {
            id: "alpha".into(),
            mode: CitationMode::SuppressAuthor,
            prefix: Vec::new(),
            suffix: vec![
                Inline::Str(",".into()),
                Inline::Space,
                Inline::Str("p.".into()),
                Inline::Space,
                Inline::Str("7".into()),
            ],
            note_number: 10,
            hash: 0,
        }],
        vec![Inline::Str("-@alpha, p. 7".into())],
    )]));

    citeproc::process(
        &mut document,
        include_str!("fixtures/citeproc-author-date.csl"),
    )
    .unwrap();
    let rendered = document.blocks.iter().rev().find_map(|block| match block {
        Block::Para(inlines) => Some(inlines),
        _ => None,
    });
    assert!(
        rendered.is_some_and(
            |inlines| matches!(inlines.as_slice(), [Inline::Str(text)] if text == "(2020, p. 7)")
        ),
        "{rendered:?}"
    );
}

#[test]
fn suppress_author_locators_are_restored_per_citation_without_duplicating_layout_prefix() {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    document.blocks.clear();
    document.metadata.remove("nocite");
    let citation = |id: &str, page: &str| Citation {
        id: id.into(),
        mode: CitationMode::SuppressAuthor,
        prefix: Vec::new(),
        suffix: vec![
            Inline::Str(",".into()),
            Inline::Space,
            Inline::Str("p.".into()),
            Inline::Space,
            Inline::Str(page.into()),
        ],
        note_number: 10,
        hash: 0,
    };
    document.blocks.push(Block::Para(vec![
        Inline::Str("First ".into()),
        Inline::Cite(
            vec![citation("alpha", "7")],
            vec![Inline::Str("-@alpha, p. 7".into())],
        ),
        Inline::Str(".".into()),
    ]));
    citeproc::process(
        &mut document,
        include_str!("fixtures/citeproc-prefix-no-suffix.csl"),
    )
    .unwrap();
    let actual = rendered_text(&document.blocks);
    assert_eq!(
        actual,
        include_str!("fixtures/citeproc-prefix-no-suffix-single.oracle.txt").trim_end()
    );

    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    document.blocks.clear();
    document.metadata.remove("nocite");
    document.blocks.push(Block::Para(vec![
        Inline::Str("Group ".into()),
        Inline::Cite(
            vec![citation("alpha", "7"), citation("beta", "9")],
            vec![Inline::Str("-@alpha, p. 7; -@beta, p. 9".into())],
        ),
        Inline::Str(".".into()),
    ]));
    citeproc::process(
        &mut document,
        include_str!("fixtures/citeproc-prefix-no-suffix.csl"),
    )
    .unwrap();
    let actual = rendered_text(&document.blocks);
    assert_eq!(
        actual,
        include_str!("fixtures/citeproc-prefix-no-suffix-group.oracle.txt").trim_end()
    );
}

#[test]
fn suppress_author_without_locator_renders_year_in_author_date_style() {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    document.blocks.push(Block::Para(vec![Inline::Cite(
        vec![Citation {
            id: "alpha".into(),
            mode: CitationMode::SuppressAuthor,
            prefix: Vec::new(),
            suffix: Vec::new(),
            note_number: 10,
            hash: 0,
        }],
        vec![Inline::Str("-@alpha".into())],
    )]));

    citeproc::process(
        &mut document,
        include_str!("fixtures/citeproc-author-date.csl"),
    )
    .unwrap();
    let rendered = document.blocks.iter().rev().find_map(|block| match block {
        Block::Para(inlines) => Some(inlines),
        _ => None,
    });
    assert!(rendered.is_some_and(
        |inlines| matches!(inlines.as_slice(), [Inline::Str(text)] if text == "(2020)")
    ));
}

#[test]
fn unsupported_locator_on_missing_reference_is_rejected() {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    document.blocks.push(Block::Para(vec![Inline::Cite(
        vec![Citation {
            id: "missing".into(),
            mode: CitationMode::NormalCitation,
            prefix: Vec::new(),
            suffix: vec![
                Inline::Str("sec.".into()),
                Inline::Space,
                Inline::Str("2".into()),
            ],
            note_number: 10,
            hash: 0,
        }],
        vec![Inline::Str("@missing".into())],
    )]));

    let error = citeproc::process(
        &mut document,
        include_str!("fixtures/citeproc-author-date.csl"),
    )
    .unwrap_err();
    assert!(error.contains("only page locators written as p. N"));
}

#[test]
fn nested_citations_inside_citation_content_are_rejected() {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    let citation = |id: &str| Citation {
        id: id.into(),
        mode: CitationMode::NormalCitation,
        prefix: Vec::new(),
        suffix: Vec::new(),
        note_number: 10,
        hash: 0,
    };
    document.blocks.push(Block::Para(vec![Inline::Cite(
        vec![citation("alpha")],
        vec![Inline::Cite(
            vec![citation("beta")],
            vec![Inline::Str("@beta".into())],
        )],
    )]));

    let error = citeproc::process(
        &mut document,
        include_str!("fixtures/citeproc-author-date.csl"),
    )
    .unwrap_err();
    assert!(error.contains("nested citations inside a citation are unsupported"));
}

#[test]
fn citation_in_a_short_table_caption_is_replaced_in_traversal_order() {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    let citation = Citation {
        id: "alpha".into(),
        mode: CitationMode::NormalCitation,
        prefix: Vec::new(),
        suffix: Vec::new(),
        note_number: 10,
        hash: 0,
    };
    document.blocks.push(Block::Table(Box::new(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: Some(vec![Inline::Cite(
                vec![citation],
                vec![Inline::Str("@alpha".into())],
            )]),
            long: Vec::new(),
        },
        columns: vec![ColumnSpec {
            alignment: Alignment::Default,
            width: None,
        }],
        head: TableHead {
            attr: Attr::empty(),
            rows: vec![Row {
                attr: Attr::empty(),
                cells: vec![Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: 1,
                    column_span: 1,
                    blocks: vec![Block::Plain(vec![Inline::Str("value".into())])],
                }],
            }],
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: Vec::new(),
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    })));

    citeproc::process(
        &mut document,
        include_str!("fixtures/citeproc-author-date.csl"),
    )
    .unwrap();
    let table = document
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Table(table) => Some(table),
            _ => None,
        })
        .expect("expected the table to remain in the document");
    assert!(matches!(
        table.caption.short.as_deref(),
        Some([Inline::Str(text)]) if text.contains("Doe")
    ));
}

#[test]
fn citations_in_figure_captions_are_processed_before_figure_content() {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    let citation = |id: &str| Citation {
        id: id.into(),
        mode: CitationMode::NormalCitation,
        prefix: Vec::new(),
        suffix: Vec::new(),
        note_number: 10,
        hash: 0,
    };
    document.blocks.push(Block::Figure(
        Attr::empty(),
        Caption {
            short: Some(vec![Inline::Cite(
                vec![citation("alpha")],
                vec![Inline::Str("@alpha".into())],
            )]),
            long: vec![Block::Para(vec![Inline::Cite(
                vec![citation("beta")],
                vec![Inline::Str("@beta".into())],
            )])],
        },
        vec![Block::Plain(vec![Inline::Cite(
            vec![citation("alpha")],
            vec![Inline::Str("@alpha".into())],
        )])],
    ));

    citeproc::process(
        &mut document,
        include_str!("fixtures/citeproc-author-date.csl"),
    )
    .unwrap();
    let caption = document
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Figure(_, caption, _) => Some(caption),
            _ => None,
        })
        .expect("expected the figure to remain in the document");
    assert!(matches!(
        caption.short.as_deref(),
        Some([Inline::Str(text)]) if text.contains("Doe")
    ));
    assert!(matches!(
        caption.long.as_slice(),
        [Block::Para(inlines)]
            if matches!(inlines.as_slice(), [Inline::Str(text)] if text.contains("Roe"))
    ));
    let body = document
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Figure(_, _, body) => Some(body),
            _ => None,
        })
        .expect("expected the figure to remain in the document");
    assert!(matches!(
        body.as_slice(),
        [Block::Plain(inlines)]
            if matches!(inlines.as_slice(), [Inline::Str(text)] if text.contains("Doe"))
    ));
}
