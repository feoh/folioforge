//! Reader adapter for txt2tags, matching Pandoc 3.14's `t2t` reader.
//!
//! Input is prepared the way the reference command line prepares t2t text:
//! UTF-8 with the byte-order mark and every carriage return removed, tabs
//! kept (the reference does not expand them for t2t, because a leading tab
//! starts a block quote), a final newline ensured and one more newline
//! appended (so a trailing blank line is significant). The header and
//! `%!` settings are only read in standalone mode, as in the reference.
use super::parser::{self, Fail, Macros, Parser};
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::Document;
use folio_core::resource::ConversionContext;

/// Extensions Pandoc 3.14 lists for `t2t` (all off by default).
const EXTENSIONS: &[&str] = &["east_asian_line_breaks"];

pub struct T2tReader;

impl Reader for T2tReader {
    fn supports_extension(&self, name: &str) -> bool {
        EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let mut east_asian_line_breaks = false;
        for extension in &options.extensions {
            match extension.name.as_str() {
                "east_asian_line_breaks" => east_asian_line_breaks = extension.enabled,
                other => {
                    return Err(FormatError::new(
                        "t2t",
                        format!("unknown extension {other:?}"),
                    ));
                }
            }
        }
        let text = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("t2t", format!("input is not UTF-8: {error}")))?;
        let macros = Macros {
            date: utc_date(std::time::SystemTime::now()),
            mtime: String::new(),
            infile: context.source().unwrap_or("-").to_owned(),
            outfile: String::new(),
        };
        let mut document = read_text(text, options.standalone, &macros)?;
        if east_asian_line_breaks {
            for value in document.metadata.values_mut() {
                crate::vimwiki::east_asian_meta(value);
            }
            crate::vimwiki::east_asian_blocks(&mut document.blocks);
        }
        Ok(document)
    }
}

/// Parse prepared txt2tags text; `standalone` enables header parsing.
pub(super) fn read_text(
    text: &str,
    standalone: bool,
    macros: &Macros,
) -> Result<Document, FormatError> {
    let text = normalize_source(text);
    let mut parser = Parser::new(&text, macros);
    let (metadata, blocks) = match parser.document(standalone) {
        Ok(parsed) => parsed,
        Err(Fail::TooDeep) => {
            return Err(FormatError::new(
                "t2t",
                format!(
                    "unexpected nesting deeper than {} levels",
                    parser::MAX_NESTING
                ),
            ));
        }
        Err(Fail::Backtrack) => {
            let (line, column) = parser.line_and_column();
            let found = if parser.at_end() {
                "end of input"
            } else {
                "input"
            };
            return Err(FormatError::new(
                "t2t",
                format!("Error at (line {line}, column {column}): unexpected {found}"),
            ));
        }
    };
    Ok(Document {
        api_version: vec![1, 23, 1, 2],
        metadata,
        blocks,
        ..Document::empty()
    })
}

/// Reference input preparation for t2t: drop a BOM and carriage returns,
/// keep tabs, ensure a final newline and append one more.
fn normalize_source(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out: String = text.chars().filter(|ch| *ch != '\r').collect();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push('\n');
    out
}

/// `%F` of the given instant in UTC (the reference uses the local zone).
fn utc_date(now: std::time::SystemTime) -> String {
    let seconds = now
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let days = (seconds / 86_400) as i64;
    // Civil-from-days (proleptic Gregorian calendar).
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn source_preparation_keeps_tabs_and_appends_a_newline() {
        assert_eq!(normalize_source("\u{feff}a\tb\r\nc"), "a\tb\nc\n\n");
        assert_eq!(normalize_source(""), "\n");
        assert_eq!(normalize_source("x\n"), "x\n\n");
        assert_eq!(normalize_source("x\n\n"), "x\n\n\n");
    }

    #[test]
    fn date_macro_is_an_iso_utc_date() {
        assert_eq!(utc_date(UNIX_EPOCH), "1970-01-01");
        assert_eq!(
            utc_date(UNIX_EPOCH + Duration::from_secs(951_782_400)),
            "2000-02-29"
        );
        assert_eq!(
            utc_date(UNIX_EPOCH + Duration::from_secs(1_798_761_599)),
            "2026-12-31"
        );
        let today = utc_date(std::time::SystemTime::now());
        let bytes = today.as_bytes();
        assert_eq!(bytes.len(), 10, "{today}");
        assert!(bytes[4] == b'-' && bytes[7] == b'-', "{today}");
    }
}
