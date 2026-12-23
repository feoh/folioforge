//! CSV and TSV readers. The first record is the table head and decides the
//! number of columns. Only CSV has quoted cells.
use crate::csl::{push_inline, text_inlines};
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, Row, Table, TableBody,
    TableFoot, TableHead,
};
use folio_core::resource::ConversionContext;

/// How many times more nodes a table may have than other documents.
const NODE_FACTOR: usize = 8;

pub struct DelimitedReader {
    delimiter: u8,
    format: &'static str,
}

impl DelimitedReader {
    pub const fn csv() -> Self {
        Self {
            delimiter: b',',
            format: "csv",
        }
    }
    pub const fn tsv() -> Self {
        Self {
            delimiter: b'\t',
            format: "tsv",
        }
    }
}

impl Reader for DelimitedReader {
    fn read(
        &self,
        source: &[u8],
        _options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let error = |message: String| FormatError::new(self.format, message);
        let source = std::str::from_utf8(source)
            .map_err(|cause| error(format!("input is not UTF-8: {cause}")))?;
        let source = source.strip_prefix('\u{feff}').unwrap_or(source);
        let source = source.replace('\r', "");
        let dialect = Dialect {
            delimiter: char::from(self.delimiter),
            quote: (self.format == "csv").then_some('"'),
            ..Dialect::default()
        };
        let mut records = records(&source, &dialect).map_err(error)?;
        if records.is_empty() {
            return Ok(empty_document());
        }
        let width = records[0].len();
        // Short records are filled up, so a small input can ask for a large table.
        let mut nodes = context
            .validation_limits()
            .max_nodes
            .saturating_mul(NODE_FACTOR);
        context.allow_document_nodes(nodes);
        let mut rows = Vec::with_capacity(records.len());
        for record in records.drain(..) {
            let words = record.iter().take(width);
            let words = words.map(|cell| cell.split_whitespace().count());
            // Each cell, the block in it, and its words with what is between them.
            nodes = nodes
                .checked_sub(1 + 2 * width + 2 * words.sum::<usize>())
                .ok_or_else(|| error("table is larger than the limit allows".into()))?;
            rows.push(row(record, width));
        }
        let mut rows = rows.into_iter();
        let table = Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: Vec::new(),
            },
            columns: (0..width)
                .map(|_| ColumnSpec {
                    alignment: Alignment::Default,
                    width: None,
                })
                .collect(),
            head: TableHead {
                attr: Attr::empty(),
                rows: rows.next().into_iter().collect(),
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: rows.collect(),
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        };
        Ok(Document {
            blocks: vec![Block::Table(Box::new(table))],
            ..empty_document()
        })
    }
}

/// How cells are written.
pub(crate) struct Dialect {
    pub(crate) delimiter: char,
    /// The mark around cells that contain delimiters or line ends.
    pub(crate) quote: Option<char>,
    /// The mark before a quote that belongs to the cell. Doubled quotes always
    /// stand for one.
    pub(crate) escape: Option<char>,
}

impl Default for Dialect {
    fn default() -> Self {
        Self {
            delimiter: ',',
            quote: Some('"'),
            escape: None,
        }
    }
}

/// The cells of each line. An error names the line it is in.
pub(crate) fn records(source: &str, dialect: &Dialect) -> Result<Vec<Vec<String>>, String> {
    let mut parser = Parser {
        rest: source,
        dialect,
    };
    parser.records().map_err(|message| {
        let line = source[..source.len() - parser.rest.len()].lines().count();
        format!("{message} near line {}", line.max(1))
    })
}

struct Parser<'a> {
    rest: &'a str,
    dialect: &'a Dialect,
}

impl Parser<'_> {
    fn records(&mut self) -> Result<Vec<Vec<String>>, &'static str> {
        let mut records = Vec::new();
        // An empty line ends the table.
        while !self.rest.is_empty() && !self.rest.starts_with('\n') {
            let record = self.record()?;
            if matches!(record.as_slice(), [cell] if cell.is_empty()) {
                return Err("unexpected empty record");
            }
            records.push(record);
            match self.rest.strip_prefix('\n') {
                Some(rest) => self.rest = rest,
                None => break,
            }
        }
        if self.rest.trim().is_empty() {
            Ok(records)
        } else {
            Err("unexpected text after the last record")
        }
    }

    fn record(&mut self) -> Result<Vec<String>, &'static str> {
        let mut cells = vec![self.cell()?];
        let delimiter = self.dialect.delimiter;
        while let Some(rest) = self.rest.strip_prefix(delimiter) {
            let is_blank = |ch| matches!(ch, ' ' | '\t') && ch != delimiter;
            self.rest = rest.trim_start_matches(is_blank);
            cells.push(self.cell()?);
        }
        Ok(cells)
    }

    fn cell(&mut self) -> Result<String, &'static str> {
        let quoted = self
            .dialect
            .quote
            .and_then(|quote| Some((quote, self.rest.strip_prefix(quote)?)));
        let Some((quote, mut rest)) = quoted else {
            let end = self
                .rest
                .find([self.dialect.delimiter, '\n'])
                .unwrap_or(self.rest.len());
            let (cell, rest) = self.rest.split_at(end);
            self.rest = rest;
            return Ok(cell.to_owned());
        };
        let mut cell = String::new();
        loop {
            let end = rest
                .find(|ch| ch == quote || Some(ch) == self.dialect.escape)
                .ok_or("unexpected end of input (unterminated quoted field)")?;
            cell.push_str(&rest[..end]);
            rest = &rest[end..];
            let mut characters = rest.chars();
            let mark = characters.next();
            match characters.next() {
                Some(next) if next == quote || mark != Some(quote) => {
                    cell.push(next);
                    rest = characters.as_str();
                }
                _ if mark == Some(quote) => {
                    self.rest = &rest[quote.len_utf8()..];
                    return Ok(cell);
                }
                _ => return Err("unexpected end of input (unterminated quoted field)"),
            }
        }
    }
}

/// The text of a cell with its line ends as line breaks.
fn lines(text: &str) -> Vec<Inline> {
    let mut inlines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if index > 0 {
            push_inline(&mut inlines, Inline::LineBreak);
        }
        for inline in text_inlines(line) {
            push_inline(&mut inlines, inline);
        }
    }
    inlines
}

/// A row with exactly `width` cells.
fn row(mut record: Vec<String>, width: usize) -> Row {
    record.resize(width, String::new());
    let cells = record
        .into_iter()
        .map(|text| Cell {
            attr: Attr::empty(),
            alignment: Alignment::Default,
            row_span: 1,
            column_span: 1,
            blocks: match lines(&text) {
                inlines if inlines.is_empty() => Vec::new(),
                inlines => vec![Block::Plain(inlines)],
            },
        })
        .collect();
    Row {
        attr: Attr::empty(),
        cells,
    }
}

fn empty_document() -> Document {
    Document {
        api_version: vec![1, 23, 1, 2],
        ..Document::empty()
    }
}

#[cfg(test)]
#[path = "delim_tests.rs"]
mod tests;
