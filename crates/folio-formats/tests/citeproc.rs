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
fn suppress_author_mode_renders_citation_without_author() {
    let source = include_str!("fixtures/citeproc-slice.json").replacen(
        "\"citationMode\":{\"t\":\"NormalCitation\"}",
        "\"citationMode\":{\"t\":\"SuppressAuthor\"}",
        1,
    );
    let mut document = json::decode(source.as_bytes()).unwrap();
    let style = include_str!("fixtures/citeproc-author-date.csl").replace(
        "<info>",
        "<info><category citation-format=\"author-date\"/>",
    );
    citeproc::process(&mut document, &style).unwrap();
    let actual = rendered_text(&document.blocks);
    let first_citation = actual
        .split("Repeat")
        .next()
        .expect("expected first citation before repeat");
    assert!(!first_citation.contains("Doe"), "{first_citation}");
    assert!(first_citation.contains("2020"), "{first_citation}");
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
