use super::*;
use folio_core::resource::ResourceOptions;
use std::path::PathBuf;

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}
fn read(reader: &DelimitedReader, input: &[u8]) -> Result<Document, FormatError> {
    reader.read(input, &FormatOptions::default(), &mut context())
}
fn table(document: &Document) -> &Table {
    match &document.blocks[0] {
        Block::Table(table) => table,
        _ => panic!("expected table"),
    }
}
fn text(cell: &Cell) -> String {
    let mut result = String::new();
    for block in &cell.blocks {
        if let Block::Plain(inlines) = block {
            for inline in inlines {
                match inline {
                    Inline::Str(value) => result.push_str(value),
                    Inline::Space => result.push(' '),
                    Inline::LineBreak => result.push('\n'),
                    other => panic!("unexpected inline: {other:?}"),
                }
            }
        }
    }
    result
}

#[test]
fn csv_quotes_records_but_tsv_splits_quotes_and_newlines_literally() {
    let csv = read(
        &DelimitedReader::csv(),
        b"name,value,note,\r\n\"a,b\",,\"line one\nline two\",\r\nlast,x,,\r\n",
    )
    .unwrap();
    let csv_table = table(&csv);
    assert_eq!(csv_table.columns.len(), 4);
    assert_eq!(csv_table.head.rows[0].cells.len(), 4);
    assert_eq!(text(&csv_table.head.rows[0].cells[0]), "name");
    assert_eq!(text(&csv_table.bodies[0].body_rows[0].cells[0]), "a,b");
    assert_eq!(text(&csv_table.bodies[0].body_rows[0].cells[1]), "");
    assert_eq!(
        text(&csv_table.bodies[0].body_rows[0].cells[2]),
        "line one\nline two"
    );
    assert_eq!(text(&csv_table.bodies[0].body_rows[1].cells[0]), "last");

    let tsv = read(
        &DelimitedReader::tsv(),
        b"name\tvalue\tnote\t\r\n\"a\tb\"\t\t\"line one\r\nline two\"\t\r\nlast\tx\t\t\r\n",
    )
    .unwrap();
    let tsv_table = table(&tsv);
    assert_eq!(tsv_table.columns.len(), 4);
    assert_eq!(tsv_table.bodies[0].body_rows.len(), 3);
    assert_eq!(text(&tsv_table.bodies[0].body_rows[0].cells[0]), "\"a");
    assert_eq!(text(&tsv_table.bodies[0].body_rows[0].cells[1]), "b\"");
    assert_eq!(text(&tsv_table.bodies[0].body_rows[0].cells[2]), "");
    assert_eq!(
        text(&tsv_table.bodies[0].body_rows[0].cells[3]),
        "\"line one"
    );
    assert_eq!(
        text(&tsv_table.bodies[0].body_rows[1].cells[0]),
        "line two\""
    );
    assert_eq!(text(&tsv_table.bodies[0].body_rows[2].cells[0]), "last");
}

#[test]
fn csv_fixture_is_independently_authored_and_variable_width_records_are_normalized() {
    let source = include_bytes!("../tests/compat/delim/independent.csv");
    let document = read(&DelimitedReader::csv(), source).unwrap();
    let table = table(&document);
    assert_eq!(table.columns.len(), 3);
    assert_eq!(table.bodies[0].body_rows.len(), 2);
    assert_eq!(table.bodies[0].body_rows[0].cells.len(), 3);
    assert_eq!(text(&table.bodies[0].body_rows[0].cells[2]), "");
    assert_eq!(
        text(&table.bodies[0].body_rows[1].cells[2]),
        "extra is truncated"
    );
}

#[test]
fn blanks_after_a_delimiter_do_not_belong_to_the_cell() {
    let csv = read(&DelimitedReader::csv(), b"header\n\"  alpha  \"\n").unwrap();
    let csv_table = table(&csv);
    assert_eq!(text(&csv_table.bodies[0].body_rows[0].cells[0]), " alpha ");

    let csv = read(&DelimitedReader::csv(), b"  \n").unwrap();
    let csv_table = table(&csv);
    assert_eq!(text(&csv_table.head.rows[0].cells[0]), " ");

    let tsv = read(&DelimitedReader::tsv(), b"  \n").unwrap();
    let tsv_table = table(&tsv);
    assert_eq!(text(&tsv_table.head.rows[0].cells[0]), " ");

    let tsv = read(&DelimitedReader::tsv(), b"header\n  alpha  \n").unwrap();
    let tsv_table = table(&tsv);
    assert_eq!(text(&tsv_table.bodies[0].body_rows[0].cells[0]), " alpha ");

    let csv = read(&DelimitedReader::csv(), b"a,  b ,\t\"c\"\n").unwrap();
    let head = &table(&csv).head.rows[0];
    assert_eq!(text(&head.cells[1]), "b ");
    assert_eq!(text(&head.cells[2]), "c");
}

#[test]
fn empty_lines_and_text_after_a_quoted_cell_are_rejected() {
    for source in ["a,b\n\n1,2\n", "\"a\"b,c\n", "\na\n"] {
        assert!(
            read(&DelimitedReader::csv(), source.as_bytes()).is_err(),
            "{source:?}"
        );
    }
}

#[test]
fn utf8_bom_is_removed_before_parsing_the_first_field() {
    let csv = read(&DelimitedReader::csv(), b"\xEF\xBB\xBFname,value\nx,y\n").unwrap();
    assert_eq!(text(&table(&csv).head.rows[0].cells[0]), "name");

    let tsv = read(&DelimitedReader::tsv(), b"\xEF\xBB\xBFname\tvalue\nx\ty\n").unwrap();
    assert_eq!(text(&table(&tsv).head.rows[0].cells[0]), "name");
}

#[test]
fn empty_minimal_and_malformed_inputs_have_stable_results() {
    assert!(
        read(&DelimitedReader::csv(), b"")
            .unwrap()
            .blocks
            .is_empty()
    );
    assert!(
        read(&DelimitedReader::tsv(), b"\r\n")
            .unwrap()
            .blocks
            .is_empty()
    );
    let minimal_document = read(&DelimitedReader::csv(), b"only header\n").unwrap();
    let minimal = table(&minimal_document);
    assert_eq!(minimal.columns.len(), 1);
    assert!(minimal.bodies[0].body_rows.is_empty());
    assert!(read(&DelimitedReader::csv(), b"a,b\nshort\nlong,record,extra\n").is_ok());
    assert!(read(&DelimitedReader::csv(), b"a,b\n\"unterminated\n").is_err());
}

#[test]
fn a_large_table_is_read_but_not_one_that_short_rows_blow_up() {
    let reader = DelimitedReader::csv();
    let mut context = context();
    let mut source = "1,2,3,4,5,6,7,8,9,10\n".repeat(40_000);
    let document = reader
        .read(source.as_bytes(), &FormatOptions::default(), &mut context)
        .unwrap();
    assert!(context.validate_document(&document).is_empty());

    source = ",".repeat(20_000) + "\n" + &"a\n".repeat(20_000);
    let error = read(&reader, source.as_bytes()).unwrap_err();
    assert!(error.message.contains("limit"), "{}", error.message);
}
