use std::io::Read;
use std::sync::Arc;

use folio_core::model::{
    Alignment, Attr, Block, BoundedReader, Caption, Cell, Citation, CitationMode, ColumnSpec,
    ContentDigest, DiagnosticCode, Document, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, MathType, MediaAsset, MediaReference, MediaStore, MetaValue, NodeId, Row,
    SourceSpan, Table, TableBody, TableFoot, TableHead, ValidationLimits,
};

fn attr() -> Attr {
    Attr {
        identifier: String::new(),
        classes: vec!["class-λ".to_owned()],
        key_values: vec![
            ("data-z".to_owned(), "first".to_owned()),
            ("data-a".to_owned(), "second".to_owned()),
        ],
    }
}

fn rich_document() -> Document {
    let digest = ContentDigest([7; 32]);
    let mut media = MediaStore::default();
    media
        .insert(MediaAsset {
            logical_paths: vec!["figures/λ.png".to_owned()],
            digest,
            media_type: Some("image/png".to_owned()),
            bytes: Arc::from([0_u8, 1, 2, 255]),
        })
        .unwrap();
    let cell = Cell {
        attr: attr(),
        alignment: Alignment::Center,
        row_span: 2,
        column_span: 3,
        blocks: vec![Block::Para(vec![
            Inline::Str("Unicode π".to_owned()),
            Inline::Note(vec![Block::Plain(vec![Inline::Str("note".to_owned())])]),
            Inline::Cite(
                vec![Citation {
                    id: "key-1".to_owned(),
                    mode: CitationMode::NormalCitation,
                    prefix: vec![Inline::Str("see".to_owned())],
                    suffix: vec![Inline::Str("p. 2".to_owned())],
                    note_number: 0,
                    hash: 0,
                }],
                vec![Inline::Str("(Author, 2024)".to_owned())],
            ),
            Inline::Math(MathType::InlineMath, "x^2".to_owned()),
        ])],
    };
    let row = Row {
        attr: Attr::empty(),
        cells: vec![cell],
    };
    let table = Block::Table(Box::new(Table {
        attr: attr(),
        caption: Caption {
            short: Some(vec![Inline::Str("short".to_owned())]),
            long: vec![Block::Para(vec![Inline::Str("long".to_owned())])],
        },
        columns: vec![ColumnSpec {
            alignment: Alignment::Center,
            width: Some(0.5),
        }],
        head: TableHead {
            attr: Attr::empty(),
            rows: vec![row.clone()],
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: vec![],
            body_rows: vec![row],
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: vec![],
        },
    }));
    Document {
        api_version: vec![1, 23, 1, 2],
        metadata: [(
            "title".to_owned(),
            MetaValue::Inlines(vec![Inline::Str("A title".to_owned())]),
        )]
        .into(),
        blocks: vec![Block::Figure(
            attr(),
            Caption {
                short: None,
                long: vec![],
            },
            vec![
                table,
                Block::Para(vec![Inline::Image(
                    attr(),
                    vec![Inline::Str("alt".to_owned())],
                    folio_core::model::Target {
                        url: "figures/λ.png".to_owned(),
                        title: String::new(),
                    },
                )]),
                Block::OrderedList(
                    ListAttributes {
                        start: 3,
                        style: ListNumberStyle::Decimal,
                        delimiter: ListNumberDelimiter::Period,
                    },
                    vec![vec![Block::Plain(vec![])]],
                ),
            ],
        )],
        source_spans: [(
            NodeId(1),
            SourceSpan {
                start_line: 1,
                start_column: 1,
                end_line: 5,
                end_column: 2,
            },
        )]
        .into(),
        media_references: vec![MediaReference {
            logical_path: "figures/λ.png".to_owned(),
            digest,
        }],
        media,
    }
}

#[test]
fn nested_ast_and_media_survive_clone_and_validation_without_mutation() {
    let doc = rich_document();
    assert!(doc.validate(&ValidationLimits::default()).is_empty());
    let round_trip = doc.clone();
    assert_eq!(doc, round_trip);
    assert_eq!(round_trip.media.len(), 1);
    assert_eq!(round_trip.media.total_bytes(), 4);
}

#[test]
fn empty_document_is_valid_and_stays_empty() {
    let doc = Document::empty();
    assert!(doc.validate(&ValidationLimits::default()).is_empty());
    assert_eq!(doc.blocks.len(), 0);
}

#[test]
fn signed_pandoc_integer_fields_are_preserved() {
    let doc = Document {
        blocks: vec![
            Block::Header(-1, Attr::empty(), vec![]),
            Block::OrderedList(
                ListAttributes {
                    start: -2,
                    style: ListNumberStyle::Decimal,
                    delimiter: ListNumberDelimiter::Period,
                },
                vec![],
            ),
        ],
        ..Document::empty()
    };
    assert_eq!(doc, doc.clone());
    assert!(matches!(
        &doc.blocks[0],
        Block::Header(level, _, _) if *level == -1
    ));
    assert!(matches!(
        &doc.blocks[1],
        Block::OrderedList(ListAttributes { start, .. }, _) if *start == -2
    ));
}

#[test]
fn validation_walks_figure_caption_content() {
    let doc = Document {
        blocks: vec![Block::Figure(
            Attr::empty(),
            Caption {
                short: Some(vec![Inline::Span(
                    Attr::empty(),
                    vec![Inline::Span(
                        Attr::empty(),
                        vec![Inline::Str("deep".to_owned())],
                    )],
                )]),
                long: vec![],
            },
            vec![],
        )],
        ..Document::empty()
    };
    let diagnostics = doc.validate(&ValidationLimits {
        max_depth: 2,
        max_nodes: 100,
    });
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::NestingLimitExceeded)
    );
}

#[test]
fn validation_reports_invalid_spans_and_missing_assets() {
    let mut doc = Document::empty();
    doc.source_spans.insert(
        NodeId(4),
        SourceSpan {
            start_line: 3,
            start_column: 2,
            end_line: 2,
            end_column: 1,
        },
    );
    doc.media_references.push(MediaReference {
        logical_path: "missing.png".to_owned(),
        digest: ContentDigest([9; 32]),
    });
    doc.blocks.push(Block::Table(Box::new(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: vec![],
        },
        columns: vec![],
        head: TableHead {
            attr: Attr::empty(),
            rows: vec![Row {
                attr: Attr::empty(),
                cells: vec![Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: 0,
                    column_span: 1,
                    blocks: vec![],
                }],
            }],
        },
        bodies: vec![],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: vec![],
        },
    })));
    let codes: Vec<_> = doc
        .validate(&ValidationLimits::default())
        .into_iter()
        .map(|d| d.code)
        .collect();
    assert!(codes.contains(&DiagnosticCode::InvalidSourceSpan));
    assert!(codes.contains(&DiagnosticCode::MissingMediaAsset));
    assert!(codes.contains(&DiagnosticCode::InvalidTableSpan));
}

#[test]
fn validation_enforces_nesting_budget() {
    let doc = Document {
        blocks: vec![Block::BlockQuote(vec![Block::BlockQuote(vec![
            Block::Plain(vec![]),
        ])])],
        ..Document::empty()
    };
    let diagnostics = doc.validate(&ValidationLimits {
        max_depth: 2,
        max_nodes: 100,
    });
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::NestingLimitExceeded)
    );
}

#[test]
fn media_store_deduplicates_and_enforces_total_byte_limit() {
    let digest = ContentDigest([1; 32]);
    let mut media = folio_core::model::MediaStore::with_limit(3);
    let asset = MediaAsset {
        logical_paths: vec!["a".to_owned()],
        digest,
        media_type: None,
        bytes: Arc::from([1_u8, 2]),
    };
    media.insert(asset.clone()).unwrap();
    let alias = MediaAsset {
        logical_paths: vec!["alias/a".to_owned()],
        ..asset.clone()
    };
    media.insert(alias).unwrap();
    media.insert(asset).unwrap();
    assert!(
        media
            .get(&digest)
            .unwrap()
            .logical_paths
            .contains(&"alias/a".to_owned())
    );
    assert_eq!(media.total_bytes(), 2);
    assert_eq!(media.len(), 1);
    let too_large = MediaAsset {
        logical_paths: vec!["b".to_owned()],
        digest: ContentDigest([2; 32]),
        media_type: None,
        bytes: Arc::from([1_u8, 2]),
    };
    assert_eq!(
        media.insert(too_large).unwrap_err().code,
        DiagnosticCode::MediaLimitExceeded
    );
}

#[test]
fn bounded_reader_never_yields_more_than_its_limit() {
    let mut reader = BoundedReader::new(&b"abcdef"[..], 3);
    let mut out = Vec::new();
    reader.read_to_end(&mut out).unwrap();
    assert_eq!(out, b"abc");
    assert_eq!(reader.remaining(), 0);
}
