use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColumnSpec, Document, Inline,
    Row, Table, TableBody, TableFoot, TableHead,
};
use folio_formats::csl::{Abbreviations, citeproc};
use folio_formats::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

fn process(document: &mut Document, style: &str) -> Result<citeproc::CiteprocReport, String> {
    let style = citeproc::CitationStyle::parse(Some(style)).map_err(|error| error.to_string())?;
    citeproc::process(document, &style, Abbreviations::default(), &HashSet::new())
}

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

fn text(inlines: &[Inline]) -> String {
    rendered_text(&[Block::Para(inlines.to_vec())])
}

/// The text of the last paragraph before the bibliography.
fn last_paragraph(document: &Document) -> String {
    let paragraph = document.blocks.iter().rev().find_map(|block| match block {
        Block::Para(inlines) => Some(text(inlines)),
        _ => None,
    });
    paragraph.expect("the document has a paragraph")
}

fn render(style: &str) -> (String, Vec<String>) {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap();
    let report = process(&mut document, style).unwrap();
    (rendered_text(&document.blocks), report.warnings)
}

#[test]
fn author_date_matches_pandoc_314_fixture_for_repeats_missing_affixes_and_nocite() {
    let (actual, warnings) = render(include_str!("fixtures/citeproc-author-date.csl"));
    assert_eq!(
        actual,
        include_str!("fixtures/citeproc-author-date.expected.txt").trim_end()
    );
    assert_eq!(warnings, ["citation missing not found"]);
}

#[test]
fn numeric_matches_pandoc_314_fixture_for_repeats_missing_affixes_and_nocite() {
    let (actual, warnings) = render(include_str!("fixtures/citeproc-numeric.csl"));
    assert_eq!(
        actual,
        include_str!("fixtures/citeproc-numeric.expected.txt").trim_end()
    );
    assert_eq!(warnings, ["citation missing not found"]);
}

#[test]
fn citation_number_range_collapse_matches_pandoc_314_oracle() {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-range.json")).unwrap();
    process(&mut document, include_str!("fixtures/citeproc-range.csl")).unwrap();
    assert_eq!(
        rendered_text(&document.blocks),
        include_str!("fixtures/citeproc-range.expected.txt").trim_end()
    );
}

#[test]
fn author_date_year_suffix_disambiguation_matches_pandoc_314_oracle() {
    let mut document = json::decode(include_bytes!("fixtures/citeproc-year-suffix.json")).unwrap();
    process(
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
fn bundled_locale_files_are_the_ones_recorded_in_licenses() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/csl/locales");
    let actual = fs::read_dir(directory)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let hash = Sha256::digest(fs::read(entry.path()).unwrap());
            let hash = hash.iter().map(|byte| format!("{byte:02x}"));
            (
                entry.file_name().into_string().unwrap(),
                hash.collect::<String>(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let recorded = include_str!("../../../LICENSES.md")
        .lines()
        .filter_map(|line| line.split_once("  locales-"))
        .map(|(hash, name)| (format!("locales-{name}"), hash.to_owned()))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(actual, recorded);
}

#[test]
fn every_bundled_locale_is_read() {
    let licenses = include_str!("../../../LICENSES.md");
    let languages = licenses
        .lines()
        .filter_map(|line| line.split_once("  locales-")?.1.strip_suffix(".xml"));
    let mut read = 0;
    for language in languages {
        let source = style(r#"<text term="page"/>"#, "").replacen(
            "class=\"in-text\"",
            &format!("class=\"in-text\" default-locale=\"{language}\""),
            1,
        );
        process(&mut slice(), &source).unwrap();
        read += 1;
    }
    assert_eq!(read, 63);
}

#[test]
fn bundled_locales_are_found_whatever_the_case_of_their_name() {
    for language in ["de-DE", "DE-de", "de"] {
        let source = style(r#"<text term="page"/>"#, "").replacen(
            "class=\"in-text\"",
            &format!("class=\"in-text\" default-locale=\"{language}\""),
            1,
        );
        let mut document = slice();
        process(&mut document, &source).unwrap();
        assert!(rendered_text(&document.blocks).contains("Seite"));
    }
}

#[test]
fn locator_words_come_from_the_language_of_the_style() {
    let (actual, warnings) = render(include_str!("fixtures/citeproc-locale-de.csl"));
    // Pandoc leaves "p." alone because German calls pages "S.".
    assert!(actual.contains("(see Doe, 2020, p.\u{a0}7)"), "{actual}");
    assert_eq!(warnings, ["citation missing not found"]);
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

    process(
        &mut document,
        include_str!("fixtures/citeproc-author-date.csl"),
    )
    .unwrap();
    let rendered = last_paragraph(&document);
    assert_eq!(rendered, "(Doe, 2020, p. 7)");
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

    process(
        &mut document,
        include_str!("fixtures/citeproc-author-date.csl"),
    )
    .unwrap();
    let rendered = last_paragraph(&document);
    assert_eq!(rendered, "(2020, p. 7)");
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
    process(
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
    process(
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

    process(
        &mut document,
        include_str!("fixtures/citeproc-author-date.csl"),
    )
    .unwrap();
    let rendered = last_paragraph(&document);
    assert_eq!(rendered, "(2020)");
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

    process(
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
        Some(inlines @ [Inline::Cite(..)]) if text(inlines).contains("Doe")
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

    process(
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
        Some(inlines @ [Inline::Cite(..)]) if text(inlines).contains("Doe")
    ));
    assert!(matches!(
        caption.long.as_slice(),
        [Block::Para(inlines)]
            if text(inlines).contains("Roe")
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
            if text(inlines).contains("Doe")
    ));
}

fn style(citation: &str, macros: &str) -> String {
    format!(
        r#"<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0">
        {macros}
        <citation disambiguate-add-names="true" disambiguate-add-givenname="true"
            disambiguate-add-year-suffix="true"><layout>{citation}</layout></citation>
        </style>"#
    )
}

fn slice() -> Document {
    json::decode(include_bytes!("fixtures/citeproc-slice.json")).unwrap()
}

#[test]
fn styles_that_refer_to_themselves_or_grow_without_bound_are_rejected() {
    let recursive = style(
        r#"<text macro="a"/>"#,
        r#"<macro name="a"><text macro="b"/></macro><macro name="b"><text macro="a"/></macro>"#,
    );
    let error = process(&mut slice(), &recursive).unwrap_err();
    assert!(error.contains("refers to itself"), "{error}");

    let mut doubling = String::from(r#"<macro name="m0"><text value="x"/></macro>"#);
    for level in 1..40 {
        let inner = format!(r#"<text macro="m{}"/>"#, level - 1).repeat(2);
        doubling.push_str(&format!(r#"<macro name="m{level}">{inner}</macro>"#));
    }
    let error = process(&mut slice(), &style(r#"<text macro="m39"/>"#, &doubling)).unwrap_err();
    assert!(error.contains("nested too deeply"), "{error}");
}

#[test]
fn an_undefined_macro_is_warned_once_across_citations_and_bibliography() {
    let source = r#"<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0">
        <citation><layout><text macro="none"/><text macro="none"/><text variable="title"/></layout></citation>
        <bibliography><layout><text macro="none"/><text macro="bib"/><text variable="title"/></layout></bibliography>
        </style>"#;
    let report = process(&mut slice(), source).unwrap();
    let warnings: Vec<_> = report
        .warnings
        .iter()
        .filter(|s| s.starts_with("undefined macro "))
        .collect();
    assert_eq!(warnings, ["undefined macro bib", "undefined macro none"]);
}

#[test]
fn an_undefined_macro_used_only_for_sorting_is_an_error() {
    for area in ["citation", "bibliography"] {
        let source = format!(
            r#"<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0">
            <citation>{citation}<layout><text variable="title"/></layout></citation>
            <bibliography>{bibliography}<layout><text variable="title"/></layout></bibliography>
            </style>"#,
            citation = if area == "citation" {
                r#"<sort><key macro="missing"/></sort>"#
            } else {
                ""
            },
            bibliography = if area == "bibliography" {
                r#"<sort><key macro="missing"/></sort>"#
            } else {
                ""
            },
        );
        assert_eq!(
            process(&mut slice(), &source).unwrap_err(),
            "the style has no macro missing"
        );
    }
}

#[test]
fn malformed_styles_are_errors() {
    for source in [
        "",
        "x",
        "<style",
        "<locale/>",
        "<style/>",
        "<style><citation/></style>",
        r#"<style><citation><layout><foo/></layout></citation></style>"#,
        r#"<style><citation><layout><text/></layout></citation></style>"#,
        &format!(
            "<style><citation><layout>{}{}</layout></citation></style>",
            "<group>".repeat(5000),
            "</group>".repeat(5000)
        ),
    ] {
        assert!(process(&mut slice(), source).is_err(), "{:.60}", source);
    }
}

#[test]
fn many_alike_references_are_told_apart_in_bounded_time() {
    use folio_formats::MetaValue;
    let string = |text: String| MetaValue::String(text);
    let references = (0..400)
        .map(|index| {
            let people = (0..12)
                .map(|person| {
                    let given = if person == 11 { index } else { 0 };
                    MetaValue::Map(
                        [
                            ("family".to_owned(), string(format!("Name{person}"))),
                            ("given".to_owned(), string(format!("Given{given}"))),
                        ]
                        .into(),
                    )
                })
                .collect();
            MetaValue::Map(
                [
                    ("id".to_owned(), string(format!("r{index}"))),
                    ("type".to_owned(), string("book".into())),
                    ("issued".to_owned(), string("2001".into())),
                    ("author".to_owned(), MetaValue::List(people)),
                ]
                .into(),
            )
        })
        .collect();
    let mut document = slice();
    document
        .metadata
        .insert("references".into(), MetaValue::List(references));
    document
        .metadata
        .insert("nocite".into(), string("@*".into()));
    let style = style(
        r#"<names variable="author"><name form="short" et-al-min="2" et-al-use-first="1"/></names>
        <date variable="issued"><date-part name="year"/></date>"#,
        "",
    );
    process(&mut document, &style).unwrap();
}
