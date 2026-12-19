//! CSV and TSV readers using RFC 4180-style quoted-record parsing.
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
    fn supports_extension(&self, name: &str) -> bool {
        match self.format {
            "csv" => name.eq_ignore_ascii_case("csv"),
            _ => name.eq_ignore_ascii_case("tsv"),
        }
    }

    fn read(
        &self,
        source: &[u8],
        _options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let source = source.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(source);
        if source.is_empty() || source.iter().all(|byte| matches!(byte, b'\r' | b'\n')) {
            return Ok(empty_document());
        }
        if self.format == "csv" && has_unclosed_quoted_field(source, self.delimiter) {
            return Err(FormatError::new(
                self.format,
                "unexpected end of input (unterminated quoted field)",
            ));
        }
        let mut parser = csv::ReaderBuilder::new()
            .delimiter(self.delimiter)
            .quoting(self.format == "csv")
            .has_headers(false)
            .flexible(true)
            .from_reader(source);
        let mut records = Vec::new();
        for record in parser.records() {
            let record = record.map_err(|error| {
                FormatError::new(self.format, format!("invalid delimited input: {error}"))
            })?;
            records.push(record.iter().map(str::to_owned).collect::<Vec<_>>());
        }
        if records.is_empty() {
            return Ok(empty_document());
        }
        let headers = records.remove(0);
        let width = headers.len();
        let trim_leading_whitespace = self.format == "tsv";
        let mut rows = vec![row(headers, width, trim_leading_whitespace)];
        rows.extend(records.into_iter().map(|mut record| {
            record.resize(width, String::new());
            record.truncate(width);
            row(record, width, trim_leading_whitespace)
        }));
        let table = Table {
            attr: empty_attr(),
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
                attr: empty_attr(),
                rows: vec![rows.remove(0)],
            },
            bodies: vec![TableBody {
                attr: empty_attr(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: rows,
            }],
            foot: TableFoot {
                attr: empty_attr(),
                rows: Vec::new(),
            },
        };
        Ok(Document {
            api_version: vec![1, 23, 1, 2],
            blocks: vec![Block::Table(Box::new(table))],
            ..Document::empty()
        })
    }
}

fn empty_document() -> Document {
    Document {
        api_version: vec![1, 23, 1, 2],
        ..Document::empty()
    }
}

fn has_unclosed_quoted_field(source: &[u8], delimiter: u8) -> bool {
    let mut in_quotes = false;
    let mut at_field_start = true;
    let mut index = 0;
    while index < source.len() {
        match source[index] {
            b'"' if in_quotes => {
                if source.get(index + 1) == Some(&b'"') {
                    index += 2;
                } else {
                    in_quotes = false;
                    index += 1;
                }
            }
            b'"' if at_field_start => {
                in_quotes = true;
                at_field_start = false;
                index += 1;
            }
            byte if byte == delimiter || byte == b'\n' || byte == b'\r' => {
                at_field_start = true;
                index += 1;
            }
            _ => {
                at_field_start = false;
                index += 1;
            }
        }
    }
    in_quotes
}

fn empty_attr() -> Attr {
    Attr {
        identifier: String::new(),
        classes: Vec::new(),
        key_values: Vec::new(),
    }
}

fn row(fields: Vec<String>, width: usize, trim_leading_whitespace: bool) -> Row {
    let cells = (0..width)
        .map(|index| {
            let content = fields.get(index).map(String::as_str).unwrap_or("");
            let content = if trim_leading_whitespace {
                content.trim_start()
            } else {
                content
            };
            Cell {
                attr: empty_attr(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: cell_blocks(content),
            }
        })
        .collect();
    Row {
        attr: empty_attr(),
        cells,
    }
}

fn cell_blocks(text: &str) -> Vec<Block> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut inlines = Vec::new();
    let mut pending = String::new();
    for ch in text.chars() {
        match ch {
            '\r' => {}
            '\n' => {
                if !pending.is_empty() {
                    inlines.push(Inline::Str(std::mem::take(&mut pending)));
                }
                inlines.push(Inline::LineBreak);
            }
            c if c.is_whitespace() => {
                if !pending.is_empty() {
                    inlines.push(Inline::Str(std::mem::take(&mut pending)));
                }
                if !matches!(inlines.last(), Some(Inline::Space | Inline::LineBreak)) {
                    inlines.push(Inline::Space);
                }
            }
            c => pending.push(c),
        }
    }
    if !pending.is_empty() {
        inlines.push(Inline::Str(pending));
    }
    if inlines.is_empty() {
        Vec::new()
    } else {
        vec![Block::Plain(inlines)]
    }
}

#[cfg(test)]
#[path = "delim_tests.rs"]
mod tests;
