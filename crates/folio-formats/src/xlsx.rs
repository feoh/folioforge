//! Bounded reader for ordinary SpreadsheetML workbooks.
use crate::office_package::{OfficePackage, RelationshipTarget, check_xml_depth};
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

struct AllocationBudget {
    limit: usize,
    used: usize,
}

impl AllocationBudget {
    fn charge(&mut self, amount: usize, description: &str) -> Result<(), String> {
        self.used = self
            .used
            .checked_add(amount)
            .filter(|used| *used <= self.limit)
            .ok_or_else(|| format!("workbook {description} allocation limit exceeded"))?;
        Ok(())
    }
}

#[derive(Default)]
struct CellData {
    reference: String,
    kind: String,
    style: usize,
    value: String,
    inline: String,
}

fn read(source: &[u8], max_nodes: usize, max_bytes: u64) -> Result<Document, String> {
    let limits = PackageLimits {
        max_member_bytes: max_bytes,
        max_total_bytes: max_bytes,
        ..PackageLimits::default()
    };
    let max_xml_depth = limits.max_xml_depth;
    let mut package =
        OfficePackage::open(Cursor::new(source), limits).map_err(|e| e.to_string())?;
    let workbook = package
        .office_document()
        .map_err(|e| e.to_string())?
        .to_owned();
    let workbook_xml = package.read_part(&workbook).map_err(|e| e.to_string())?;
    check_xml_depth(&workbook_xml, max_xml_depth).map_err(|e| e.to_string())?;
    let mut budget = AllocationBudget {
        limit: max_nodes,
        used: 0,
    };
    let mut sheets = Vec::new();
    let mut date_1904 = false;
    let mut in_sheets = false;
    let mut xml = XmlReader::from_reader(workbook_xml.as_slice());
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if name == "workbookPr" {
                    for a in e.attributes().with_checks(true) {
                        let a = a.map_err(|e| e.to_string())?;
                        if a.key.local_name().as_ref() == b"date1904" {
                            let value = a
                                .decoded_and_normalized_value(
                                    quick_xml::XmlVersion::Implicit1_0,
                                    xml.decoder(),
                                )
                                .map_err(|e| e.to_string())?;
                            date_1904 = matches!(value.as_ref(), "1" | "true");
                        }
                    }
                }
                if name == "sheets" {
                    in_sheets = true;
                }
                if name == "sheet" && in_sheets {
                    let mut rel = None;
                    for a in e.attributes().with_checks(true) {
                        let a = a.map_err(|e| e.to_string())?;
                        if a.key.local_name().as_ref() == b"id" {
                            rel = Some(
                                a.decoded_and_normalized_value(
                                    quick_xml::XmlVersion::Implicit1_0,
                                    xml.decoder(),
                                )
                                .map_err(|e| e.to_string())?
                                .into_owned(),
                            );
                        }
                    }
                    if let Some(rel) = rel {
                        budget.charge(1, "sheet list")?;
                        let mut sheet_name = String::new();
                        for a in e.attributes().with_checks(true) {
                            let a = a.map_err(|e| e.to_string())?;
                            if a.key.local_name().as_ref() == b"name" {
                                sheet_name = a
                                    .decoded_and_normalized_value(
                                        quick_xml::XmlVersion::Implicit1_0,
                                        xml.decoder(),
                                    )
                                    .map_err(|e| e.to_string())?
                                    .into_owned();
                            }
                        }
                        sheets.push((rel, sheet_name));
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
        let bytes = package.read_part(&part).map_err(|e| e.to_string())?;
        check_xml_depth(&bytes, max_xml_depth).map_err(|e| e.to_string())?;
        parse_shared(&bytes, &mut budget)?
    } else {
        Vec::new()
    };
    let styles = relations
        .values()
        .find(|r| r.relationship_type.ends_with("/styles"))
        .and_then(|r| match &r.target {
            RelationshipTarget::Internal(p) => Some(p.clone()),
            _ => None,
        })
        .map(|part| {
            let bytes = package.read_part(&part).map_err(|e| e.to_string())?;
            check_xml_depth(&bytes, max_xml_depth).map_err(|e| e.to_string())?;
            Ok::<_, String>(bytes)
        })
        .transpose()?
        .map(|bytes| parse_styles(&bytes, &mut budget))
        .transpose()?
        .unwrap_or_default();
    let mut blocks = Vec::new();
    for (sheet_index, (rel_id, sheet_name)) in sheets.into_iter().enumerate() {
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
        check_xml_depth(&bytes, max_xml_depth).map_err(|e| e.to_string())?;
        let rows = parse_sheet(&bytes, &shared, &styles, date_1904, &mut budget)?;
        blocks.push(Block::Header(
            2,
            Attr {
                identifier: format!("sheet-{}", sheet_index + 1),
                classes: Vec::new(),
                key_values: Vec::new(),
            },
            sheet_name
                .split_whitespace()
                .enumerate()
                .flat_map(|(index, word)| {
                    let mut inlines = Vec::with_capacity(2);
                    if index > 0 {
                        inlines.push(Inline::Space);
                    }
                    inlines.push(Inline::Str(word.to_owned()));
                    inlines
                })
                .collect(),
        ));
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
                            blocks: match cells.get(i) {
                                Some(blocks) if !blocks.is_empty() => blocks.clone(),
                                _ => vec![Block::Plain(Vec::new())],
                            },
                        })
                        .collect(),
                })
                .collect();
            let mut rows = rows;
            let head_row = rows.remove(0);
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
                    rows: vec![head_row],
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

fn parse_styles(bytes: &[u8], budget: &mut AllocationBudget) -> Result<Vec<bool>, String> {
    let mut custom = std::collections::HashMap::new();
    let mut style_formats = Vec::new();
    let mut in_cell_xfs = false;
    let mut xml = XmlReader::from_reader(bytes);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                b"numFmt" => {
                    let mut id = None;
                    let mut code = None;
                    for a in e.attributes().with_checks(true) {
                        let a = a.map_err(|e| e.to_string())?;
                        match a.key.local_name().as_ref() {
                            b"numFmtId" => {
                                id = Some(
                                    a.decoded_and_normalized_value(
                                        quick_xml::XmlVersion::Implicit1_0,
                                        xml.decoder(),
                                    )
                                    .map_err(|e| e.to_string())?
                                    .parse::<u32>()
                                    .map_err(|e| e.to_string())?,
                                )
                            }
                            b"formatCode" => {
                                code = Some(
                                    a.decoded_and_normalized_value(
                                        quick_xml::XmlVersion::Implicit1_0,
                                        xml.decoder(),
                                    )
                                    .map_err(|e| e.to_string())?
                                    .into_owned(),
                                )
                            }
                            _ => {}
                        }
                    }
                    if let (Some(id), Some(code)) = (id, code) {
                        if !custom.contains_key(&id) {
                            budget.charge(1, "style format")?;
                        }
                        custom.insert(id, is_date_format(&code));
                    }
                }
                b"cellXfs" => in_cell_xfs = true,
                b"xf" if in_cell_xfs => {
                    let mut id = 0;
                    for a in e.attributes().with_checks(true) {
                        let a = a.map_err(|e| e.to_string())?;
                        if a.key.local_name().as_ref() == b"numFmtId" {
                            id = a
                                .decoded_and_normalized_value(
                                    quick_xml::XmlVersion::Implicit1_0,
                                    xml.decoder(),
                                )
                                .map_err(|e| e.to_string())?
                                .parse::<u32>()
                                .map_err(|e| e.to_string())?;
                        }
                    }
                    budget.charge(1, "style vector")?;
                    style_formats.push(
                        custom
                            .get(&id)
                            .copied()
                            .unwrap_or_else(|| builtin_date_format(id)),
                    );
                }
                _ => {}
            },
            Ok(Event::End(e)) if e.local_name().as_ref() == b"cellXfs" => in_cell_xfs = false,
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(style_formats)
}

fn builtin_date_format(id: u32) -> bool {
    matches!(id, 14..=22 | 27..=36 | 45..=47 | 50..=58)
}

fn is_date_format(format: &str) -> bool {
    let mut clean = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for ch in format.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' {
            quoted = !quoted;
            continue;
        }
        if !quoted {
            clean.push(ch.to_ascii_lowercase());
        }
    }
    clean.contains('y')
        || clean.contains('d')
        || clean.contains('h')
        || clean.contains('s')
        || clean.contains("am/pm")
}

fn excel_date(value: &str, date_1904: bool) -> Result<String, String> {
    let serial = value
        .parse::<f64>()
        .map_err(|_| "invalid Excel date value")?;
    if !serial.is_finite() || !(0.0..=2_958_465.0).contains(&serial) {
        return Err("Excel date value is outside supported range".into());
    }
    // Pandoc's XLSX reader projects date/time serials to whole calendar days.
    let days = serial.floor() as i64;
    if !date_1904 && (days == 0 || days == 60) {
        return Ok(value.to_owned());
    }
    let adjusted = if !date_1904 && days >= 60 {
        days - 1
    } else {
        days
    };
    let z = adjusted + if date_1904 { 695_361 } else { 693_900 };
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += if month <= 2 { 1 } else { 0 };
    Ok(format!("{year:04}-{month:02}-{day:02}"))
}

fn parse_shared(bytes: &[u8], budget: &mut AllocationBudget) -> Result<Vec<String>, String> {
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
                budget.charge(1, "shared-string vector")?;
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
    styles: &[bool],
    date_1904: bool,
    budget: &mut AllocationBudget,
) -> Result<Vec<Vec<Vec<Block>>>, String> {
    let mut rows = Vec::new();
    let mut row: Option<ParsedRow> = None;
    let mut cell: Option<CellData> = None;
    let mut capture = "";
    let mut max_width = 0usize;
    let mut allocated_rows = 0usize;
    let mut allocated_cells = 0usize;
    let mut xml = XmlReader::from_reader(bytes);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let n = e.local_name();
                match n.as_ref() {
                    b"mergeCell" => {}
                    b"row" => {
                        let mut index = None;
                        for a in e.attributes().with_checks(true) {
                            let a = a.map_err(|e| e.to_string())?;
                            if a.key.local_name().as_ref() == b"r" {
                                let value = a
                                    .decoded_and_normalized_value(
                                        quick_xml::XmlVersion::Implicit1_0,
                                        xml.decoder(),
                                    )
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
                                        .decoded_and_normalized_value(
                                            quick_xml::XmlVersion::Implicit1_0,
                                            xml.decoder(),
                                        )
                                        .map_err(|e| e.to_string())?
                                        .into_owned()
                                }
                                b"t" => {
                                    c.kind = a
                                        .decoded_and_normalized_value(
                                            quick_xml::XmlVersion::Implicit1_0,
                                            xml.decoder(),
                                        )
                                        .map_err(|e| e.to_string())?
                                        .into_owned()
                                }
                                b"s" => {
                                    c.style = a
                                        .decoded_and_normalized_value(
                                            quick_xml::XmlVersion::Implicit1_0,
                                            xml.decoder(),
                                        )
                                        .map_err(|e| e.to_string())?
                                        .parse::<usize>()
                                        .map_err(|e| e.to_string())?;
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
                    b"f" => capture = "f",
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
                        budget.charge(1, "cell reference")?;
                        let (col, reference_row) = cell_index(&c.reference)
                            .ok_or_else(|| format!("invalid cell reference {}", c.reference))?;
                        if *row_index != reference_row {
                            return Err(format!(
                                "cell reference {} row {} does not match worksheet row {}",
                                c.reference,
                                reference_row + 1,
                                *row_index + 1
                            ));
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
                            _ if styles.get(c.style).copied().unwrap_or(false) => {
                                excel_date(&c.value, date_1904)?
                            }
                            _ => c.value,
                        };
                        let mut inlines = Vec::new();
                        for word in text.split_whitespace() {
                            if !inlines.is_empty() {
                                inlines.push(Inline::Space);
                            }
                            inlines.push(Inline::Str(word.to_owned()));
                        }
                        let blocks = if inlines.is_empty() {
                            Vec::new()
                        } else {
                            vec![Block::Plain(inlines)]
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
                        let cells = row_count
                            .checked_mul(max_width)
                            .ok_or("worksheet cell allocation limit exceeded")?;
                        if row_count > allocated_rows {
                            budget.charge(row_count - allocated_rows, "row")?;
                            allocated_rows = row_count;
                        }
                        if cells > allocated_cells {
                            budget.charge(cells - allocated_cells, "cell")?;
                            allocated_cells = cells;
                        }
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
    fn styles_identify_dates_without_reformatting_numeric_values() {
        let xml = br#"<styleSheet><numFmts><numFmt numFmtId="164" formatCode="0.00%"/><numFmt numFmtId="165" formatCode="yyyy-mm-dd"/></numFmts><cellXfs><xf numFmtId="0"/><xf numFmtId="2"/><xf numFmtId="14"/><xf numFmtId="164"/><xf numFmtId="165"/></cellXfs></styleSheet>"#;
        let mut budget = AllocationBudget {
            limit: 100,
            used: 0,
        };
        let styles = parse_styles(xml, &mut budget).unwrap();
        assert_eq!(styles, [false, false, true, false, true]);
        assert_eq!(excel_date("45292", false).unwrap(), "2024-01-01");
        assert_eq!(excel_date("1", false).unwrap(), "1900-01-01");
        assert_eq!(excel_date("0", false).unwrap(), "0");
        assert_eq!(excel_date("60", false).unwrap(), "60");
        assert_eq!(excel_date("0", true).unwrap(), "1904-01-01");
        assert_eq!(excel_date("60", true).unwrap(), "1904-03-01");
        assert!(excel_date("not-a-number", false).is_err());
        assert_eq!(excel_date("45292.5", false).unwrap(), "2024-01-01");
    }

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
    fn worksheet_xml_depth_accepts_256_and_rejects_257() {
        let max_depth = PackageLimits::default().max_xml_depth;
        let accepted = format!(
            "{}<sheetData/>{}",
            "<x>".repeat(max_depth - 1),
            "</x>".repeat(max_depth - 1)
        );
        let rejected = format!(
            "{}<sheetData/>{}",
            "<x>".repeat(max_depth),
            "</x>".repeat(max_depth)
        );
        assert_eq!(max_depth, 256);
        check_xml_depth(accepted.as_bytes(), max_depth).unwrap();
        assert!(check_xml_depth(rejected.as_bytes(), max_depth).is_err());
    }

    #[test]
    fn worksheet_cell_row_must_match_containing_row() {
        let xml = b"<worksheet><sheetData><row r=\"1\"><c r=\"A2\"><v>misplaced</v></c></row></sheetData></worksheet>";
        let error = parse_sheet(
            xml,
            &[],
            &[],
            false,
            &mut AllocationBudget { limit: 10, used: 0 },
        )
        .unwrap_err();
        assert!(error.contains("cell reference A2 row 2 does not match worksheet row 1"));
    }

    #[test]
    fn sparse_cell_row_reference_preserves_empty_rows() {
        let xml = b"<worksheet><sheetData><row r=\"1\"><c r=\"A1\"><v>top</v></c></row><row r=\"4\"><c r=\"C4\"><v>bottom</v></c></row></sheetData></worksheet>";
        let rows = parse_sheet(
            xml,
            &[],
            &[],
            false,
            &mut AllocationBudget { limit: 18, used: 0 },
        )
        .unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].len(), 1);
        assert!(rows[1].is_empty());
        assert!(rows[2].is_empty());
        assert_eq!(rows[3].len(), 3);
        assert!(
            parse_sheet(
                xml,
                &[],
                &[],
                false,
                &mut AllocationBudget { limit: 17, used: 0 }
            )
            .is_err()
        );
    }
    #[test]
    fn merged_cells_follow_pandocs_unspanned_cell_projection() {
        let xml = b"<worksheet><sheetData><row r=\"1\"><c r=\"A1\"><v>ordinary</v></c></row></sheetData><mergeCells count=\"1\"><mergeCell ref=\"A1:B2\"/></mergeCells></worksheet>";
        let rows = parse_sheet(
            xml,
            &[],
            &[],
            false,
            &mut AllocationBudget { limit: 10, used: 0 },
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].len(), 1);
    }

    #[test]
    fn workbook_allocation_budget_is_shared_by_sheets_and_tables() {
        let mut budget = AllocationBudget { limit: 3, used: 0 };
        let one_cell = b"<worksheet><sheetData><row r=\"1\"><c r=\"A1\"><v>x</v></c></row></sheetData></worksheet>";
        parse_sheet(one_cell, &[], &[], false, &mut budget).unwrap();
        assert!(parse_sheet(one_cell, &[], &[], false, &mut budget).is_err());

        let mut shared_budget = AllocationBudget { limit: 2, used: 0 };
        assert!(
            parse_shared(
                b"<sst><si><t>a</t></si><si><t>b</t></si><si><t>c</t></si></sst>",
                &mut shared_budget
            )
            .is_err()
        );
        let styles_xml = b"<styleSheet><cellXfs><xf/><xf/><xf/></cellXfs></styleSheet>";
        let mut style_budget = AllocationBudget { limit: 2, used: 0 };
        assert!(parse_styles(styles_xml, &mut style_budget).is_err());
    }

    #[test]
    fn malformed_worksheet_xml_is_rejected() {
        for xml in [
            b"<worksheet><sheetData></worksheet>".as_slice(),
            b"<worksheet><sheetData><row".as_slice(),
        ] {
            assert!(
                parse_sheet(
                    xml,
                    &[],
                    &[],
                    false,
                    &mut AllocationBudget {
                        limit: 1_000_000,
                        used: 0
                    }
                )
                .is_err()
            );
        }
    }

    #[test]
    fn empty_worksheet_has_no_rows() {
        assert_eq!(
            parse_sheet(
                b"<worksheet><sheetData/></worksheet>",
                &[],
                &[],
                false,
                &mut AllocationBudget {
                    limit: 1_000_000,
                    used: 0
                }
            )
            .unwrap(),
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
                parse_sheet(
                    xml.as_bytes(),
                    &[],
                    &[],
                    false,
                    &mut AllocationBudget {
                        limit: 1_000_000,
                        used: 0
                    }
                )
                .is_err(),
                "{reference}"
            );
        }
        let xml = b"<worksheet><sheetData><row><c r=\"A1\"><v>1</v></c><c r=\"B1\"><v>2</v></c></row></sheetData></worksheet>";
        assert!(
            parse_sheet(
                xml,
                &[],
                &[],
                false,
                &mut AllocationBudget { limit: 1, used: 0 }
            )
            .is_err()
        );
    }
}
