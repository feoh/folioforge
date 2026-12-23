//! SpreadsheetML workbooks to the document model: a heading and a table for
//! each sheet.
#[cfg(test)]
mod limit_tests;
mod values;

use self::values::{DateFormat, parse_number, print_number};
use crate::{
    docx::xml,
    office_parts::OfficeParts,
    pptx::reader::graphics::chart_tables,
    registry::{FormatError, FormatOptions, Reader},
    xml_tree::{Element, words},
};
use folio_core::{
    model::{
        Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, Row, Table, TableBody,
        TableFoot, TableHead,
    },
    resource::ConversionContext,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::RangeInclusive,
};

pub struct XlsxReader;

impl Reader for XlsxReader {
    fn read(
        &self,
        source: &[u8],
        _: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context
            .check_input_size(source.len())
            .map_err(|error| FormatError::new("xlsx", error.message))?;
        read(source, context).map_err(|message| FormatError::new("xlsx", message))
    }
}

/// Bytes that cells may copy from the table of shared strings.
const MAX_REPEATED_TEXT: usize = 64 * 1024 * 1024;

/// What one document may hold, across all of its sheets.
struct CellBudget {
    /// Cells, the block in each of them, and their inlines.
    nodes: usize,
    /// The part of them that cells without a value may be.
    filled: usize,
    /// Text that cells may take from the shared strings.
    shared_bytes: usize,
}

impl CellBudget {
    fn charge(&mut self, rows: usize, columns: usize) -> Result<(), String> {
        self.nodes = rows
            .checked_mul(columns)
            .and_then(|cells| self.nodes.checked_sub(cells))
            .ok_or("workbook covers more cells than the limit allows")?;
        Ok(())
    }

    fn charge_filled(&mut self, nodes: usize) -> Result<(), String> {
        self.filled = self
            .filled
            .checked_sub(nodes)
            .ok_or("workbook has more empty cells than the limit allows")?;
        Ok(())
    }

    /// Charge the words of a cell with the spaces and styles around them.
    fn charge_words(&mut self, text: &str) -> Result<(), String> {
        self.nodes = self
            .nodes
            .checked_sub(text.split_whitespace().count() * 2 + 1)
            .ok_or("cells hold more words than the limit allows")?;
        Ok(())
    }

    fn charge_shared(&mut self, bytes: usize) -> Result<(), String> {
        self.shared_bytes = self
            .shared_bytes
            .checked_sub(bytes)
            .ok_or("cells repeat more shared text than the limit allows")?;
        Ok(())
    }
}

#[derive(Clone, Default)]
struct CellStyle {
    date: Option<DateFormat>,
    bold: bool,
    italic: bool,
}

struct Workbook {
    shared_strings: Vec<String>,
    styles: Vec<CellStyle>,
    date_1904: bool,
}

struct SheetCell {
    text: String,
    bold: bool,
    italic: bool,
}

/// Row, counted from one, and column, counted from zero.
type Position = (usize, usize);

fn read(source: &[u8], context: &mut ConversionContext) -> Result<Document, String> {
    let mut parts = OfficeParts::open_large(source, context)?;
    let main = parts.main_part()?;
    let root = parts
        .part(&main)?
        .ok_or_else(|| format!("missing workbook {main}"))?;
    let relationships = parts.relationships(&main)?;
    let related = |kind: &str, default: &'static str| {
        relationships
            .by_kind(kind)
            .map_or(default, |relationship| relationship.target.as_str())
    };
    let mut shared_strings = Vec::new();
    parts.stream_part(
        related("sharedStrings", "xl/sharedStrings.xml"),
        &["si"],
        &mut |item| {
            shared_strings.push(rich_text(&item));
            Ok(())
        },
    )?;
    let workbook = Workbook {
        shared_strings,
        styles: parts
            .part(related("styles", "xl/styles.xml"))?
            .map(|root| read_styles(&root))
            .unwrap_or_default(),
        date_1904: root
            .child("workbookPr")
            .is_some_and(|properties| is_true(properties.value("date1904"))),
    };
    let allowance = context.node_allowance();
    let max_nodes = allowance.for_workbook();
    context.allow_document_nodes(max_nodes);
    let mut budget = CellBudget {
        nodes: max_nodes,
        filled: allowance.for_filled_table(),
        shared_bytes: MAX_REPEATED_TEXT,
    };
    let mut document = Document {
        api_version: vec![1, 23, 1, 2],
        ..Document::empty()
    };
    let sheets = root.child("sheets").ok_or("workbook has no sheet list")?;
    for (index, sheet) in sheets.named("sheet").enumerate() {
        let id = sheet
            .attributes
            .iter()
            .find_map(|(name, value)| name.ends_with(":id").then_some(value))
            .ok_or("sheet has no relationship")?;
        let part = &relationships
            .by_id(id)
            .filter(|relationship| !relationship.external)
            .ok_or_else(|| format!("missing sheet relationship {id}"))?
            .target;
        let mut cells = BTreeMap::new();
        let worksheet = parts
            .stream_part(part, SHEET_ROWS, &mut |row| {
                read_row(&row, &workbook, &mut budget, &mut cells)
            })?
            .ok_or_else(|| format!("missing worksheet {part}"))?;
        let name = match sheet.attribute("name") {
            Some(name) => words(name),
            None => vec![Inline::Str(format!("Sheet{}", index + 1))],
        };
        let mut attr = Attr::empty();
        attr.identifier = format!("sheet-{}", index + 1);
        document.blocks.push(Block::Header(2, attr, name));
        document
            .blocks
            .extend(sheet_table(cells, &worksheet, &mut budget)?);
        document
            .blocks
            .extend(sheet_charts(part, &mut parts, &mut budget)?);
    }
    Ok(document)
}

/// Charts of the drawing that belongs to a sheet, as tables of their data.
/// Like Pandoc, this leaves out parts that are missing or malformed.
fn sheet_charts(
    sheet: &str,
    parts: &mut OfficeParts<'_>,
    budget: &mut CellBudget,
) -> Result<Vec<Block>, String> {
    let relationships = parts.relationships(sheet)?;
    let Some(drawing) = relationships.by_kind("drawing") else {
        return Ok(Vec::new());
    };
    let Ok(Some(root)) = parts.normalized_part(&drawing.target) else {
        return Ok(Vec::new());
    };
    let relationships = parts.relationships(&drawing.target)?;
    let mut references = Vec::new();
    chart_references(&root, &mut references);
    let mut charts = Vec::new();
    for reference in references {
        let Some(relationship) = relationships.by_id(reference) else {
            continue;
        };
        if let Ok(Some(chart)) = parts.normalized_part(&relationship.target) {
            charts.extend(chart_tables(&chart, &mut budget.nodes)?);
        }
    }
    Ok(charts)
}

/// Relationships of the charts anywhere in a drawing, in document order.
fn chart_references<'a>(element: &'a xml::Element, references: &mut Vec<&'a str>) {
    if element.name.rsplit(':').next() == Some("chart") {
        references.extend(element.attr("r:id"));
    }
    for child in element.elements() {
        chart_references(child, references);
    }
}

/// Children without a namespace prefix, the only ones that Pandoc looks at
/// inside worksheets, styles and shared strings.
fn plain<'a>(element: &'a Element, name: &'a str) -> impl Iterator<Item = &'a Element> {
    element
        .named(name)
        .filter(|element| element.prefix.is_empty())
}

fn is_true(value: &str) -> bool {
    matches!(value, "1" | "true")
}

/// Text of a string item, without its phonetic guides.
fn rich_text(item: &Element) -> String {
    let mut text = String::new();
    for child in item.elements() {
        match child.name.as_str() {
            "t" => text.push_str(&child.text()),
            "r" => {
                for run in plain(child, "t") {
                    text.push_str(&run.text());
                }
            }
            _ => {}
        }
    }
    text
}

fn read_styles(root: &Element) -> Vec<CellStyle> {
    let formats: HashMap<u32, Option<DateFormat>> = plain(root, "numFmts")
        .flat_map(|formats| plain(formats, "numFmt"))
        .filter_map(|format| {
            let id = format.value("numFmtId").parse().ok()?;
            Some((id, DateFormat::from_code(format.attribute("formatCode")?)))
        })
        .collect();
    // Pandoc does not look at the value, so `<b val="0"/>` is bold too.
    let has = |font: &Element, name: &str| plain(font, name).next().is_some();
    let fonts: Vec<(bool, bool)> = plain(root, "fonts")
        .flat_map(|fonts| plain(fonts, "font"))
        .map(|font| (has(font, "b"), has(font, "i")))
        .collect();
    plain(root, "cellXfs")
        .flat_map(|styles| plain(styles, "xf"))
        .map(|style| {
            let format = style.value("numFmtId").parse().unwrap_or(0);
            let (bold, italic) = style
                .value("fontId")
                .parse::<usize>()
                .ok()
                .and_then(|font| fonts.get(font).copied())
                .unwrap_or_default();
            CellStyle {
                date: formats
                    .get(&format)
                    .copied()
                    .unwrap_or_else(|| DateFormat::builtin(format)),
                bold,
                italic,
            }
        })
        .collect()
}

/// Position of a reference such as `B12`. Letters count from `A` whatever
/// their case, so `a` is column 33 as it is for Pandoc.
fn parse_reference(reference: &str) -> Option<Position> {
    let split = reference.find(|c: char| !c.is_ascii_alphabetic())?;
    let (letters, digits) = reference.split_at(split);
    if letters.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let column = letters.bytes().try_fold(0usize, |column, letter| {
        column
            .checked_mul(26)?
            .checked_add(usize::from(letter - b'A') + 1)
    })?;
    let row = digits.parse().ok().filter(|row| *row > 0)?;
    Some((row, column - 1))
}

fn read_cell(
    cell: &Element,
    workbook: &Workbook,
    budget: &mut CellBudget,
) -> Result<SheetCell, String> {
    let style = cell
        .value("s")
        .parse::<usize>()
        .ok()
        .and_then(|index| workbook.styles.get(index).cloned())
        .unwrap_or_default();
    let value = plain(cell, "v").next().map(Element::text);
    let text = match cell.value("t") {
        "s" => {
            let shared = value
                .and_then(|value| value.trim().parse::<usize>().ok())
                .and_then(|index| workbook.shared_strings.get(index));
            budget.charge_shared(shared.map_or(0, String::len))?;
            shared.cloned()
        }
        "inlineStr" => plain(cell, "is").next().map(rich_text),
        "b" => value.map(|value| if value == "1" { "TRUE" } else { "FALSE" }.into()),
        _ => value.map(|value| match parse_number(&value) {
            Some(number) => style
                .date
                .and_then(|date| date.print(number, workbook.date_1904))
                .unwrap_or_else(|| print_number(number)),
            None => value,
        }),
    };
    Ok(SheetCell {
        text: text.unwrap_or_default(),
        bold: style.bold,
        italic: style.italic,
    })
}

/// Merged ranges by their first cell. When two start at one cell, the later
/// one counts.
fn merged_ranges(worksheet: &Element) -> BTreeMap<Position, Position> {
    plain(worksheet, "mergeCells")
        .flat_map(|ranges| plain(ranges, "mergeCell"))
        .filter_map(|range| {
            let (start, end) = range.value("ref").split_once(':')?;
            Some((parse_reference(start)?, parse_reference(end)?))
        })
        .filter(|(start, end)| end.0 >= start.0 && end.1 >= start.1)
        .collect()
}

/// Path of the rows below the root of a worksheet.
const SHEET_ROWS: &[&str] = &["sheetData", "row"];

fn read_row(
    row: &Element,
    workbook: &Workbook,
    budget: &mut CellBudget,
    cells: &mut BTreeMap<Position, SheetCell>,
) -> Result<(), String> {
    for cell in plain(row, "c") {
        if let Some(position) = cell.attribute("r").and_then(parse_reference) {
            cells.insert(position, read_cell(cell, workbook, budget)?);
        }
    }
    Ok(())
}

fn sheet_table(
    cells: BTreeMap<Position, SheetCell>,
    worksheet: &Element,
    budget: &mut CellBudget,
) -> Result<Option<Block>, String> {
    let Some((&(first_row, _), _)) = cells.first_key_value() else {
        return Ok(None);
    };
    let first_column = cells.keys().map(|(_, column)| *column).min().unwrap_or(0);
    let last_column = cells.keys().map(|(_, column)| *column).max().unwrap_or(0);
    let last_row = cells
        .iter()
        .rev()
        .find(|(_, cell)| !cell.text.trim().is_empty())
        .map_or(first_row, |((row, _), _)| *row);
    let columns = first_column..=last_column;
    let (rows, width) = (last_row - first_row + 1, last_column - first_column + 1);
    // Each cell has one block.
    budget.charge(rows, width.saturating_mul(2))?;
    budget.charge_filled(rows * width * 2 - cells.len().min(rows * width) * 2)?;

    let grid = Grid {
        cells,
        merged: merged_ranges(worksheet),
        columns,
    };
    Ok(Some(Block::Table(Box::new(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: vec![
            ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            };
            width
        ],
        head: TableHead {
            attr: Attr::empty(),
            rows: grid.rows(first_row..=first_row, budget)?,
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: grid.rows(first_row + 1..=last_row, budget)?,
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    }))))
}

struct Grid {
    cells: BTreeMap<Position, SheetCell>,
    merged: BTreeMap<Position, Position>,
    columns: RangeInclusive<usize>,
}

impl Grid {
    /// Rows of the head or the body. Merged ranges end where the section does.
    fn rows(
        &self,
        section: RangeInclusive<usize>,
        budget: &mut CellBudget,
    ) -> Result<Vec<Row>, String> {
        let mut covered = HashSet::new();
        let mut spans = HashMap::new();
        for (&start, &end) in &self.merged {
            if !section.contains(&start.0) || !self.columns.contains(&start.1) {
                continue;
            }
            let end = (end.0.min(*section.end()), end.1.min(*self.columns.end()));
            let (height, width) = (end.0 - start.0 + 1, end.1 - start.1 + 1);
            if (height, width) == (1, 1) {
                continue;
            }
            budget.charge(height, width)?;
            spans.insert(start, (height, width));
            for row in start.0..=end.0 {
                for column in start.1..=end.1 {
                    if (row, column) != start {
                        covered.insert((row, column));
                    }
                }
            }
        }
        let mut rows = Vec::new();
        for row in section {
            let mut cells = Vec::new();
            for column in self.columns.clone() {
                let position = (row, column);
                if covered.contains(&position) {
                    continue;
                }
                let (row_span, column_span) = spans.get(&position).copied().unwrap_or((1, 1));
                let content = match self.cells.get(&position) {
                    Some(cell) => {
                        budget.charge_words(&cell.text)?;
                        cell_inlines(cell)
                    }
                    None => Vec::new(),
                };
                cells.push(Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: row_span as _,
                    column_span: column_span as _,
                    blocks: vec![Block::Plain(content)],
                });
            }
            cells.shrink_to_fit();
            rows.push(Row {
                attr: Attr::empty(),
                cells,
            });
        }
        Ok(rows)
    }
}

fn cell_inlines(cell: &SheetCell) -> Vec<Inline> {
    let mut inlines = words(&cell.text);
    if cell.bold {
        inlines = vec![Inline::Strong(inlines)];
    }
    if cell.italic {
        inlines = vec![Inline::Emph(inlines)];
    }
    inlines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml_tree::{self, Content};

    fn table(markup: &str, limit: usize) -> Result<Option<Block>, String> {
        let source = format!("<worksheet>{markup}</worksheet>");
        let parsed = xml_tree::parse(&source, Default::default())?;
        let Some(Content::Element(worksheet)) = parsed.first() else {
            return Err("no worksheet".into());
        };
        let workbook = Workbook {
            shared_strings: Vec::new(),
            styles: Vec::new(),
            date_1904: false,
        };
        let mut budget = CellBudget {
            nodes: limit,
            filled: limit,
            shared_bytes: MAX_REPEATED_TEXT,
        };
        let mut cells = BTreeMap::new();
        for row in plain(worksheet, "sheetData").flat_map(|data| plain(data, "row")) {
            read_row(row, &workbook, &mut budget, &mut cells)?;
        }
        sheet_table(cells, worksheet, &mut budget)
    }

    #[test]
    fn repeated_shared_strings_draw_on_one_budget() {
        let mut budget = CellBudget {
            nodes: 10,
            filled: 10,
            shared_bytes: 10,
        };
        assert!(budget.charge_shared(6).is_ok());
        assert!(budget.charge_shared(4).is_ok());
        assert!(budget.charge_shared(1).unwrap_err().contains("shared text"));
    }

    #[test]
    fn references_need_a_column_and_a_row() {
        assert_eq!(parse_reference("A1"), Some((1, 0)));
        assert_eq!(parse_reference("AA20"), Some((20, 26)));
        for reference in ["", "A", "1", "A0", "$A$1", "A1x", "ZZZZZZZZZZZZZZZZZZZZ1"] {
            assert_eq!(parse_reference(reference), None, "{reference}");
        }
    }

    #[test]
    fn distant_cells_and_overlapping_ranges_exhaust_the_cell_budget() {
        let distant = r#"<sheetData><row><c r="A1"><v>1</v></c><c r="XFD1048576"><v>1</v></c></row></sheetData>"#;
        assert!(table(distant, 1_000_000).is_err());
        let ranges = r#"<mergeCell ref="A1:J1"/><mergeCell ref="B1:J1"/><mergeCell ref="C1:J1"/>"#;
        let overlapping = format!(
            r#"<sheetData><row><c r="A1"><v>1</v></c><c r="J1"/></row></sheetData><mergeCells>{ranges}</mergeCells>"#
        );
        assert!(table(&overlapping, 100).is_ok());
        assert!(table(&overlapping, 30).is_err());
    }

    #[test]
    fn a_sheet_without_cells_has_no_table() {
        assert!(matches!(table("<sheetData/>", 10), Ok(None)));
        assert!(matches!(table("", 10), Ok(None)));
    }
}
