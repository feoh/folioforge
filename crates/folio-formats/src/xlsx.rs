//! Bounded reader for ordinary SpreadsheetML workbooks.
use crate::office_package::{OfficePackage, RelationshipTarget};
use crate::package::PackageLimits;
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, Row, Table, TableBody,
    TableFoot, TableHead,
};
use folio_core::resource::ConversionContext;
use quick_xml::{Reader as XmlReader, events::Event};
use std::io::Cursor;

pub struct XlsxReader;
impl Reader for XlsxReader {
    fn supports_extension(&self, name: &str) -> bool {
        name == "xlsx"
    }
    fn read(
        &self,
        source: &[u8],
        _: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context
            .check_input_size(source.len())
            .map_err(|error| FormatError::new("xlsx", error.to_string()))?;
        read(
            source,
            context.validation_limits().max_nodes,
            context.max_input_bytes(),
        )
        .map_err(|message| FormatError::new("xlsx", message))
    }
}

type ParsedRow = (usize, Vec<(usize, Vec<Block>)>);

#[derive(Default)]
struct CellData {
    reference: String,
    kind: String,
    value: String,
    inline: String,
    formula_cached: bool,
}

fn read(source: &[u8], max_nodes: usize, max_bytes: u64) -> Result<Document, String> {
    let limits = PackageLimits {
        max_member_bytes: max_bytes,
        max_total_bytes: max_bytes,
        ..PackageLimits::default()
    };
    let mut package =
        OfficePackage::open(Cursor::new(source), limits).map_err(|e| e.to_string())?;
    let workbook = package
        .office_document()
        .map_err(|e| e.to_string())?
        .to_owned();
    let workbook_xml = package.read_part(&workbook).map_err(|e| e.to_string())?;
    let mut sheets = Vec::new();
    let mut in_sheets = false;
    let mut xml = XmlReader::from_reader(workbook_xml.as_slice());
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if name == "sheets" {
                    in_sheets = true;
                }
                if name == "sheet" && in_sheets {
                    let mut rel = None;
                    for a in e.attributes().with_checks(true) {
                        let a = a.map_err(|e| e.to_string())?;
                        if a.key.local_name().as_ref() == b"id" {
                            rel = Some(
                                a.decode_and_unescape_value(xml.decoder())
                                    .map_err(|e| e.to_string())?
                                    .into_owned(),
                            );
                        }
                    }
                    if let Some(rel) = rel {
                        sheets.push(rel);
                    }
                }
            }
            Ok(Event::End(e)) if e.local_name().as_ref() == b"sheets" => in_sheets = false,
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let relations = package
        .relationships(&workbook)
        .ok_or("workbook has no relationships")?
        .clone();
    let shared_part = relations
        .values()
        .find(|r| r.relationship_type.ends_with("/sharedStrings"))
        .and_then(|r| match &r.target {
            RelationshipTarget::Internal(p) => Some(p.clone()),
            _ => None,
        });
    let shared = if let Some(part) = shared_part {
        parse_shared(&package.read_part(&part).map_err(|e| e.to_string())?)?
    } else {
        Vec::new()
    };
    let mut blocks = Vec::new();
    for rel_id in sheets {
        let rel = relations
            .get(&rel_id)
            .ok_or_else(|| format!("worksheet relationship missing: {rel_id}"))?;
        if !rel.relationship_type.ends_with("/worksheet") {
            return Err("sheet relationship is not a worksheet".into());
        }
        let part = match &rel.target {
            RelationshipTarget::Internal(p) => p.clone(),
            RelationshipTarget::External(_) => {
                return Err("external worksheet is not supported".into());
            }
        };
        let bytes = package.read_part(&part).map_err(|e| e.to_string())?;
        let rows = parse_sheet(&bytes, &shared, max_nodes)?;
        if !rows.is_empty() {
            let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);
            let rows: Vec<Row> = rows
                .into_iter()
                .map(|cells| Row {
                    attr: Attr::empty(),
                    cells: (0..width)
                        .map(|i| Cell {
                            attr: Attr::empty(),
                            alignment: Alignment::Default,
                            row_span: 1,
                            column_span: 1,
                            blocks: cells.get(i).cloned().unwrap_or_default(),
                        })
                        .collect(),
                })
                .collect();
            let columns = vec![
                ColumnSpec {
                    alignment: Alignment::Default,
                    width: None
                };
                width
            ];
            blocks.push(Block::Table(Box::new(Table {
                attr: Attr::empty(),
                caption: Caption {
                    short: None,
                    long: Vec::new(),
                },
                columns,
                head: TableHead {
                    attr: Attr::empty(),
                    rows: Vec::new(),
                },
                bodies: vec![TableBody {
                    attr: Attr::empty(),
                    row_head_columns: 0,
                    intermediate_head: Vec::new(),
                    body_rows: rows,
                }],
                foot: TableFoot {
                    attr: Attr::empty(),
                    rows: Vec::new(),
                },
            })));
        }
    }
    Ok(Document {
        api_version: vec![1, 23, 1, 2],
        blocks,
        ..Document::empty()
    })
}

fn parse_shared(bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut current = None;
    let mut xml = XmlReader::from_reader(bytes);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if e.local_name().as_ref() == b"si" => {
                current = Some(String::new())
            }
            Ok(Event::Text(t)) if current.is_some() => current.as_mut().unwrap().push_str(
                &quick_xml::escape::unescape(&t.decode().map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?,
            ),
            Ok(Event::End(e)) if e.local_name().as_ref() == b"si" => {
                out.push(current.take().unwrap_or_default())
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(out)
}

fn parse_sheet(
    bytes: &[u8],
    shared: &[String],
    max_nodes: usize,
) -> Result<Vec<Vec<Vec<Block>>>, String> {
    let mut rows = Vec::new();
    let mut row: Option<ParsedRow> = None;
    let mut cell: Option<CellData> = None;
    let mut capture = "";
    let mut max_width = 0usize;
    let mut xml = XmlReader::from_reader(bytes);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let n = e.local_name();
                match n.as_ref() {
                    b"mergeCell" => {
                        let mut reference = None;
                        for a in e.attributes().with_checks(true) {
                            let a = a.map_err(|e| e.to_string())?;
                            if a.key.local_name().as_ref() == b"ref" {
                                reference = Some(
                                    a.decode_and_unescape_value(xml.decoder())
                                        .map_err(|e| e.to_string())?
                                        .into_owned(),
                                );
                            }
                        }
                        return Err(format!(
                            "merged worksheet cells are not supported (range {})",
                            reference.as_deref().unwrap_or("without a reference")
                        ));
                    }
                    b"row" => {
                        let mut index = None;
                        for a in e.attributes().with_checks(true) {
                            let a = a.map_err(|e| e.to_string())?;
                            if a.key.local_name().as_ref() == b"r" {
                                let value = a
                                    .decode_and_unescape_value(xml.decoder())
                                    .map_err(|e| e.to_string())?;
                                index = Some(
                                    value
                                        .parse::<usize>()
                                        .ok()
                                        .filter(|row| (1..=1_048_576).contains(row))
                                        .ok_or("invalid worksheet row index")?
                                        - 1,
                                );
                            }
                        }
                        row = Some((index.unwrap_or(rows.len()), Vec::new()));
                    }
                    b"c" => {
                        let mut c = CellData::default();
                        for a in e.attributes().with_checks(true) {
                            let a = a.map_err(|e| e.to_string())?;
                            match a.key.local_name().as_ref() {
                                b"r" => {
                                    c.reference = a
                                        .decode_and_unescape_value(xml.decoder())
                                        .map_err(|e| e.to_string())?
                                        .into_owned()
                                }
                                b"t" => {
                                    c.kind = a
                                        .decode_and_unescape_value(xml.decoder())
                                        .map_err(|e| e.to_string())?
                                        .into_owned()
                                }
                                _ => {}
                            }
                        }
                        cell = Some(c)
                    }
                    b"v" => capture = "v",
                    b"t" => {
                        if cell.is_some() {
                            capture = "t"
                        }
                    }
                    b"f" => {
                        if let Some(c) = cell.as_mut() {
                            c.formula_cached = true
                        }
                        capture = "f"
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if let Some(c) = cell.as_mut() {
                    let s = quick_xml::escape::unescape(&t.decode().map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())?
                        .into_owned();
                    match capture {
                        "v" => c.value.push_str(&s),
                        "t" => c.inline.push_str(&s),
                        _ => {}
                    }
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"v" | b"t" | b"f" => capture = "",
                b"c" => {
                    if let (Some(c), Some((row_index, cells))) = (cell.take(), row.as_mut()) {
                        let (col, reference_row) = cell_index(&c.reference)
                            .ok_or_else(|| format!("invalid cell reference {}", c.reference))?;
                        if *row_index != reference_row {
                            *row_index = reference_row;
                        }
                        let text = match c.kind.as_str() {
                            "s" => shared
                                .get(
                                    c.value
                                        .parse::<usize>()
                                        .map_err(|_| "invalid shared string index")?,
                                )
                                .cloned()
                                .ok_or("shared string index out of range")?,
                            "inlineStr" => c.inline,
                            "b" => {
                                if c.value == "1" {
                                    "TRUE".into()
                                } else {
                                    "FALSE".into()
                                }
                            }
                            _ => c.value,
                        };
                        let blocks = if text.is_empty() {
                            Vec::new()
                        } else {
                            vec![Block::Plain(vec![Inline::Str(text)])]
                        };
                        cells.push((col, blocks));
                    }
                }
                b"row" => {
                    if let Some((row_index, r)) = row.take() {
                        let width = r.iter().map(|(c, _)| c + 1).max().unwrap_or(0);
                        max_width = max_width.max(width);
                        let row_count = row_index
                            .checked_add(1)
                            .ok_or("worksheet row limit exceeded")?;
                        row_count
                            .checked_mul(max_width)
                            .filter(|count| *count <= max_nodes)
                            .ok_or("worksheet cell allocation limit exceeded")?;
                        if row_count > 1_048_576 {
                            return Err("worksheet row limit exceeded".into());
                        }
                        while rows.len() < row_count {
                            rows.push(Vec::new());
                        }
                        let mut cells = vec![Vec::new(); width];
                        for (c, v) in r {
                            cells[c] = v;
                        }
                        rows[row_index] = cells
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(rows)
}
fn cell_index(reference: &str) -> Option<(usize, usize)> {
    let bytes = reference.as_bytes();
    let split = bytes.iter().position(u8::is_ascii_digit)?;
    if split == 0 || split == bytes.len() {
        return None;
    }
    let mut column = 0usize;
    for &byte in &bytes[..split] {
        if !byte.is_ascii_alphabetic() {
            return None;
        }
        column = column
            .checked_mul(26)?
            .checked_add((byte.to_ascii_uppercase() - b'A' + 1) as usize)?;
        if column > 16_384 {
            return None;
        }
    }
    let row_bytes = &bytes[split..];
    if row_bytes[0] == b'0' || !row_bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let row = reference[split..].parse::<usize>().ok()?;
    if !(1..=1_048_576).contains(&row) {
        return None;
    }
    Some((column - 1, row - 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cell_reference_columns_are_sparse_and_case_insensitive() {
        assert_eq!(cell_index("A1").map(|(column, _)| column), Some(0));
        assert_eq!(cell_index("z99").map(|(column, _)| column), Some(25));
        assert_eq!(cell_index("AA2").map(|(column, _)| column), Some(26));
        assert_eq!(cell_index("1A"), None);
        assert_eq!(cell_index("XFD1048576"), Some((16_383, 1_048_575)));
        for reference in ["XFE1", "A1048577", "A0", "A01", "A1junk", "AAAA1"] {
            assert_eq!(cell_index(reference), None, "{reference}");
        }
    }
    #[test]
    fn malformed_and_truncated_archives_fail_without_panicking() {
        assert!(read(&[], 1_000_000, 32 * 1024 * 1024).is_err());
        assert!(read(b"PK\\x03\\x04truncated", 1_000_000, 32 * 1024 * 1024).is_err());
    }
    #[test]
    fn only_xlsx_extension_is_supported() {
        assert!(XlsxReader.supports_extension("xlsx"));
        assert!(!XlsxReader.supports_extension("east_asian_line_breaks"));
    }
    #[test]
    fn sparse_cell_row_reference_preserves_empty_rows() {
        let xml = b"<worksheet><sheetData><row r=\"1\"><c r=\"A1\"><v>top</v></c></row><row r=\"4\"><c r=\"C4\"><v>bottom</v></c></row></sheetData></worksheet>";
        let rows = parse_sheet(xml, &[], 12).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].len(), 1);
        assert!(rows[1].is_empty());
        assert!(rows[2].is_empty());
        assert_eq!(rows[3].len(), 3);
        assert!(parse_sheet(xml, &[], 11).is_err());
    }
    #[test]
    fn merged_cells_are_rejected_instead_of_silently_flattened() {
        let xml = b"<worksheet><mergeCells count=\"1\"><mergeCell ref=\"A1:B2\"/></mergeCells></worksheet>";
        let error = parse_sheet(xml, &[], 1_000_000).unwrap_err();
        assert!(error.contains("merged worksheet cells are not supported"));
        assert!(error.contains("A1:B2"));
    }

    #[test]
    fn malformed_worksheet_xml_is_rejected() {
        for xml in [
            b"<worksheet><sheetData></worksheet>".as_slice(),
            b"<worksheet><sheetData><row".as_slice(),
        ] {
            assert!(parse_sheet(xml, &[], 1_000_000).is_err());
        }
    }

    #[test]
    fn empty_worksheet_has_no_rows() {
        assert_eq!(
            parse_sheet(b"<worksheet><sheetData/></worksheet>", &[], 1_000_000).unwrap(),
            Vec::<Vec<Vec<Block>>>::new()
        );
    }
    #[test]
    fn invalid_cell_references_and_excessive_allocation_are_rejected() {
        for reference in ["XFE1", "A1048577", "A0", "A1junk"] {
            let xml = format!(
                "<worksheet><sheetData><row><c r=\"{reference}\"><v>1</v></c></row></sheetData></worksheet>"
            );
            assert!(
                parse_sheet(xml.as_bytes(), &[], 1_000_000).is_err(),
                "{reference}"
            );
        }
        let xml = b"<worksheet><sheetData><row><c r=\"A1\"><v>1</v></c><c r=\"B1\"><v>2</v></c></row></sheetData></worksheet>";
        assert!(parse_sheet(xml, &[], 1).is_err());
    }
}
