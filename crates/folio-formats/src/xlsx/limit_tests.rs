use super::*;
use crate::package::write_deterministic;
use folio_core::resource::{ResourceOptions, ResourceQuotas};

const CHART: &str = r#"xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

fn relationships(entries: &[(&str, &str, &str)]) -> String {
    let entries: String = entries
        .iter()
        .map(|(id, kind, target)| {
            format!(r#"<Relationship Id="{id}" Type="urn:x/{kind}" Target="{target}"/>"#)
        })
        .collect();
    format!("<Relationships>{entries}</Relationships>")
}

/// A workbook with one sheet and other parts, which may replace the usual ones.
fn workbook(sheet: &str, parts: &[(&str, &str)]) -> Vec<u8> {
    let workbook =
        r#"<workbook xmlns:r="urn:r"><sheets><sheet name="S" r:id="s"/></sheets></workbook>"#;
    let sheet = format!("<worksheet>{sheet}</worksheet>");
    let package = relationships(&[("w", "officeDocument", "xl/workbook.xml")]);
    let related = relationships(&[("s", "worksheet", "sheet.xml")]);
    let mut members: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (name, content) in [
        ("_rels/.rels", package.as_str()),
        ("xl/workbook.xml", workbook),
        ("xl/_rels/workbook.xml.rels", &related),
        ("xl/sheet.xml", &sheet),
    ]
    .iter()
    .chain(parts)
    {
        members.insert((*name).to_owned(), content.as_bytes().to_vec());
    }
    write_deterministic(&members).unwrap()
}

fn read_within(source: &[u8], quotas: ResourceQuotas) -> Result<Document, String> {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas,
        source: None,
    })
    .unwrap();
    let document = XlsxReader
        .read(source, &FormatOptions::default(), &mut context)
        .map_err(|error| error.message)?;
    assert!(context.validate_document(&document).is_empty());
    Ok(document)
}

fn body_rows(document: &Document) -> usize {
    match document.blocks.last() {
        Some(Block::Table(table)) => table.bodies[0].body_rows.len(),
        other => panic!("no table: {other:?}"),
    }
}

fn assert_fails(result: Result<Document, String>, expected: &str) {
    let message = result.unwrap_err();
    assert!(message.contains(expected), "{message}");
}

#[test]
fn a_value_in_the_last_row_is_read() {
    let sheet = r#"<sheetData><row><c r="A1"><v>1</v></c></row><row><c r="A1048576"><v>2</v></c></row></sheetData>"#;
    let document = read_within(&workbook(sheet, &[]), ResourceQuotas::default()).unwrap();
    assert_eq!(body_rows(&document), 1_048_575);
}

#[test]
fn rows_and_shared_strings_may_exceed_the_node_limit_of_one_part() {
    let quotas = ResourceQuotas {
        max_nodes: 1000,
        ..ResourceQuotas::default()
    };
    let rows: String = (1..=900)
        .map(|row| format!(r#"<row><c r="A{row}" t="s"><v>{}</v></c></row>"#, row - 1))
        .collect();
    let strings: String = (1..=900).map(|n| format!("<si><t>s{n}</t></si>")).collect();
    let strings = format!("<sst>{strings}</sst>");
    let source = workbook(
        &format!("<sheetData>{rows}</sheetData>"),
        &[("xl/sharedStrings.xml", &strings)],
    );
    assert_eq!(body_rows(&read_within(&source, quotas).unwrap()), 899);
}

#[test]
fn cells_and_words_beyond_the_limit_are_errors() {
    let quotas = ResourceQuotas {
        max_nodes: 100,
        ..ResourceQuotas::default()
    };
    let distant = r#"<sheetData><row><c r="A1"/><c r="A500"><v>1</v></c></row></sheetData>"#;
    assert_fails(
        read_within(&workbook(distant, &[]), quotas),
        "more cells than the limit",
    );
    let words = format!(
        r#"<sheetData><row><c r="A1" t="inlineStr"><is><t>{}</t></is></c></row></sheetData>"#,
        "a ".repeat(500)
    );
    assert_fails(
        read_within(&workbook(&words, &[]), quotas),
        "more words than the limit",
    );
}

#[test]
fn every_part_has_a_node_limit() {
    let quotas = ResourceQuotas {
        max_nodes: 100,
        ..ResourceQuotas::default()
    };
    let wide_row = format!("<sheetData><row>{}</row></sheetData>", "<c/>".repeat(100));
    assert_fails(
        read_within(&workbook(&wide_row, &[]), quotas),
        "more than 100 nodes",
    );
    let styles = format!("<styleSheet>{}</styleSheet>", "<xf/>".repeat(100));
    assert_fails(
        read_within(&workbook("", &[("xl/styles.xml", &styles)]), quotas),
        "more than 100 nodes",
    );
}

#[test]
fn only_streamed_parts_may_be_larger_than_an_input() {
    let quotas = ResourceQuotas {
        max_resource_bytes: 4000,
        max_total_bytes: 40_000,
        ..ResourceQuotas::default()
    };
    // Comments keep the size of the package and its parts apart.
    let filler = |size: usize| {
        let text: String = (0..size / 8).map(|n| format!("{:08x}", n % 9)).collect();
        format!("<!--{text}-->")
    };
    let sheet = r#"<sheetData><row><c r="A1"><v>1</v></c></row></sheetData>"#;
    let large = format!("{sheet}{}", filler(20_000));
    assert!(read_within(&workbook(&large, &[]), quotas).is_ok());
    let styles = format!("<styleSheet>{}</styleSheet>", filler(8000));
    assert_fails(
        read_within(&workbook(sheet, &[("xl/styles.xml", &styles)]), quotas),
        "larger than the limit for one part",
    );
    let excessive = format!("{sheet}{}", filler(48_000));
    assert_fails(
        read_within(&workbook(&excessive, &[]), quotas),
        "member bytes",
    );
}

#[test]
fn nesting_is_limited() {
    let quotas = ResourceQuotas {
        max_depth: 20,
        ..ResourceQuotas::default()
    };
    let nested = |depth: usize| {
        let sheet = format!("{}{}", "<x>".repeat(depth), "</x>".repeat(depth));
        read_within(&workbook(&sheet, &[]), quotas)
    };
    assert!(nested(19).is_ok());
    assert_fails(nested(20), "nest deeper than 20");
}

#[test]
fn points_of_a_chart_count_as_cells() {
    let drawing = format!(r#"<d {CHART}><c:chart r:id="c"/></d>"#);
    let chart = |index: usize| {
        let chart = format!(
            r#"<c:chartSpace {CHART}><c:chart><c:plotArea><c:barChart><c:ser><c:val><c:numLit><c:pt idx="{index}"><c:v>1</c:v></c:pt></c:numLit></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#
        );
        workbook(
            "",
            &[
                (
                    "xl/_rels/sheet.xml.rels",
                    &relationships(&[("d", "drawing", "drawing.xml")]),
                ),
                ("xl/drawing.xml", &drawing),
                (
                    "xl/_rels/drawing.xml.rels",
                    &relationships(&[("c", "chart", "chart.xml")]),
                ),
                ("xl/chart.xml", &chart),
            ],
        )
    };
    let document = read_within(&chart(3), ResourceQuotas::default()).unwrap();
    assert!(matches!(
        document.blocks[..],
        [Block::Header(..), Block::Div(..)]
    ));
    assert_fails(
        read_within(&chart(4_000_000_000), ResourceQuotas::default()),
        "more points than the limit",
    );
}

#[test]
fn damaged_packages_are_errors() {
    let source = workbook("", &[]);
    for damaged in [&[][..], b"PK\x03\x04truncated", &source[..source.len() / 2]] {
        assert!(read_within(damaged, ResourceQuotas::default()).is_err());
    }
    for sheet in ["<sheetData>", "<sheetData><row", "</worksheet>"] {
        assert_fails(
            read_within(&workbook(sheet, &[]), ResourceQuotas::default()),
            "xl/sheet.xml",
        );
    }
}
