//! CSV and TSV readers. The first record is the table head and decides the
//! number of columns. Only CSV has quoted cells.
use crate::csl::{push_inline, text_inlines};
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, Row, Table, TableBody,
    TableFoot, TableHead,
};
use folio_core::resource::ConversionContext;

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
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let error = |message: String| FormatError::new(self.format, message);
        let source = std::str::from_utf8(source)
            .map_err(|cause| error(format!("input is not UTF-8: {cause}")))?;
        let source = source.strip_prefix('\u{feff}').unwrap_or(source);
        let source = source.replace('\r', "");
        let mut parser = Parser {
            rest: &source,
            delimiter: char::from(self.delimiter),
            quoted: self.format == "csv",
        };
        let mut records = parser.records().map_err(|message| {
            let line = source[..source.len() - parser.rest.len()].lines().count();
            error(format!("{message} near line {}", line.max(1)))
        })?;
        if records.is_empty() {
            return Ok(empty_document());
        }
        let width = records[0].len();
        let mut rows = records.drain(..).map(|record| row(record, width));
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

struct Parser<'a> {
    rest: &'a str,
    delimiter: char,
    /// Whether cells may be written in double quotes.
    quoted: bool,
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
        while let Some(rest) = self.rest.strip_prefix(self.delimiter) {
            // Blanks after a delimiter do not belong to the cell.
            let is_blank = |ch| matches!(ch, ' ' | '\t') && ch != self.delimiter;
            self.rest = rest.trim_start_matches(is_blank);
            cells.push(self.cell()?);
        }
        Ok(cells)
    }

    fn cell(&mut self) -> Result<String, &'static str> {
        let Some(mut rest) = self.rest.strip_prefix('"').filter(|_| self.quoted) else {
            let end = self
                .rest
                .find([self.delimiter, '\n'])
                .unwrap_or(self.rest.len());
            let (cell, rest) = self.rest.split_at(end);
            self.rest = rest;
            return Ok(cell.to_owned());
        };
        let mut cell = String::new();
        loop {
            let (text, tail) = rest
                .split_once('"')
                .ok_or("unexpected end of input (unterminated quoted field)")?;
            cell.push_str(text);
            match tail.strip_prefix('"') {
                Some(tail) => {
                    cell.push('"');
                    rest = tail;
                }
                None => {
                    self.rest = tail;
                    return Ok(cell);
                }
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
