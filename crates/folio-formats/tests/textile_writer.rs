use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, Row, Table, TableBody,
    TableFoot, TableHead,
};
use folio_formats::registry::{BufferedOutput, Direction, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

#[test]
fn textile_writer_matches_independent_pandoc_fixtures() {
    let registry = FormatRegistry::builtins();
    assert!(registry.names(Direction::Output).contains(&"textile"));
    assert!(registry.names(Direction::Input).contains(&"textile"));
    for (source, expected) in [
        (
            include_bytes!("compat/textile/writer/probe.json").as_slice(),
            include_bytes!("compat/textile/writer/probe.textile").as_slice(),
        ),
        (
            include_bytes!("compat/textile/writer/table.json").as_slice(),
            include_bytes!("compat/textile/writer/table.textile").as_slice(),
        ),
        (
            include_bytes!("compat/textile/writer/minimal.json").as_slice(),
            include_bytes!("compat/textile/writer/minimal.textile").as_slice(),
        ),
        (
            include_bytes!("compat/textile/writer/empty.json").as_slice(),
            include_bytes!("compat/textile/writer/empty.textile").as_slice(),
        ),
    ] {
        let document = folio_formats::json::decode(source).unwrap();
        let mut output = BufferedOutput::default();
        registry
            .writer("textile")
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, expected);
        let mut standalone = BufferedOutput::default();
        registry
            .writer("textile")
            .unwrap()
            .write(
                &document,
                &FormatOptions {
                    standalone: true,
                    ..FormatOptions::default()
                },
                &mut context(),
                &mut standalone,
            )
            .unwrap();
        let expected = if document.blocks.is_empty() {
            b""
        } else {
            expected
        };
        assert_eq!(standalone.main, expected);
    }
}

#[test]
fn textile_table_cells_escape_metacharacters_and_keep_paragraph_boundaries() {
    let attr = Attr::empty();
    let cell = |blocks| Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks,
    };
    let row = |cells| Row {
        attr: Attr::empty(),
        cells,
    };
    let document = Document {
        api_version: vec![1, 23, 1, 2],
        metadata: Default::default(),
        source_spans: Default::default(),
        media_references: Vec::new(),
        media: Default::default(),
        blocks: vec![Block::Table(Box::new(Table {
            attr: attr.clone(),
            caption: Caption {
                short: None,
                long: Vec::new(),
            },
            columns: vec![ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            }],
            head: TableHead {
                attr: attr.clone(),
                rows: vec![row(vec![cell(vec![Block::Plain(vec![Inline::Str(
                    "Head".into(),
                )])])])],
            },
            bodies: vec![TableBody {
                attr: attr.clone(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: vec![row(vec![cell(vec![
                    Block::Para(vec![Inline::Str("A|B".into())]),
                    Block::Para(vec![Inline::Str("second".into())]),
                ])])],
            }],
            foot: TableFoot {
                attr,
                rows: Vec::new(),
            },
        }))],
    };
    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer("textile")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap();
    assert_eq!(output.main, b"|_. Head|\n|A&#124;B\n\nsecond|\n");
}
