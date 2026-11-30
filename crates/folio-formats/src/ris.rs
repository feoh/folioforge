//! RIS bibliography reader candidate.
//!
//! Reads ER-terminated RIS records into CSL-shaped `references` metadata. The
//! parser is deliberately record-scoped: fields from malformed or incomplete
//! records cannot leak into later records. The supported field mappings and
//! recovery boundary are documented in `tests/compat/ris/reader/README.md`.

use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Citation, CitationMode, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;
use std::fmt;

pub struct RisReader;

impl Reader for RisReader {
    fn supports_extension(&self, name: &str) -> bool {
        name.eq_ignore_ascii_case("ris")
    }

    fn read(
        &self,
        source: &[u8],
        _options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let input = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("ris", format!("input is not UTF-8: {error}")))?;
        read(input).map_err(|error| FormatError::new("ris", error.to_string()))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RisError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for RisError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RIS line {}: {}", self.line, self.message)
    }
}
impl std::error::Error for RisError {}

#[derive(Default)]
struct Record {
    fields: BTreeMap<String, Vec<String>>,
    start_line: usize,
}

/// Parse RIS bibliography data to a document with CSL-shaped references.
///
/// Lines must use a two-character tag followed by whitespace, a hyphen, and
/// whitespace. Records end at `ER  -`; a nonempty unfinished final record is
/// accepted at EOF. Unknown tags are ignored, as in Pandoc's RIS reader.
pub fn read(input: &str) -> Result<Document, RisError> {
    let mut references = Vec::new();
    let mut current = Record::default();
    let mut recovered_at_unterminated_record = false;
    let lines = input.lines().collect::<Vec<_>>();
    for (line_index, raw_line) in lines.iter().enumerate() {
        let line_number = line_index + 1;
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            if current.start_line != 0 {
                return Err(RisError {
                    line: line_number,
                    message: "blank line inside RIS record".into(),
                });
            }
            continue;
        }
        let Some((tag, value)) = parse_tag(line) else {
            return Err(RisError {
                line: line_number,
                message: "unexpected continuation or malformed line; expected a two-character RIS tag, '  - ', and a value".into(),
            });
        };
        if tag == "TY" {
            if current.start_line != 0 {
                // Pandoc emits the unfinished record, then stops parsing at the
                // unexpected next TY rather than accepting another record.
                references.push(record_to_meta(&current));
                recovered_at_unterminated_record = true;
                break;
            }
            current = Record {
                start_line: line_number,
                fields: BTreeMap::new(),
            };
        } else if current.start_line == 0 {
            return Err(RisError {
                line: line_number,
                message: "record must begin with TY".into(),
            });
        }
        if tag == "ER" {
            references.push(record_to_meta(&current));
            current = Record::default();
        } else if tag != "TY" {
            current
                .fields
                .entry(tag.to_owned())
                .or_default()
                .push(value.trim().to_owned());
        } else {
            current
                .fields
                .entry("TY".into())
                .or_default()
                .push(value.trim().to_owned());
        }
    }
    if current.start_line != 0 && !recovered_at_unterminated_record {
        return Err(RisError {
            line: lines.len() + 1,
            message: "unexpected '\\n' (unterminated RIS record; expected ER)".into(),
        });
    }
    let mut document = Document::empty();
    document.api_version = vec![1, 23, 1, 2];
    document.metadata.insert(
        "nocite".into(),
        MetaValue::Inlines(vec![Inline::Cite(
            vec![Citation {
                id: "*".into(),
                mode: CitationMode::NormalCitation,
                prefix: Vec::new(),
                suffix: Vec::new(),
                note_number: 0,
                hash: 0,
            }],
            vec![Inline::Str("[@*]".into())],
        )]),
    );
    document
        .metadata
        .insert("references".into(), MetaValue::List(references));
    Ok(document)
}

fn parse_tag(line: &str) -> Option<(&str, &str)> {
    let bytes = line.as_bytes();
    if bytes.len() < 5 || !bytes[0].is_ascii_alphanumeric() || !bytes[1].is_ascii_alphanumeric() {
        return None;
    }
    if &bytes[2..5] != b"  -" {
        return None;
    }
    let value = line[5..].strip_prefix(' ').unwrap_or(&line[5..]);
    Some((&line[..2], value))
}

fn record_to_meta(record: &Record) -> MetaValue {
    let fields = &record.fields;
    let mut out = BTreeMap::new();
    let kind = first(fields, "TY").unwrap_or("GEN");
    out.insert("type".into(), MetaValue::String(csl_type(kind).into()));
    out.insert(
        "id".into(),
        MetaValue::String(
            first(fields, "ID")
                .or_else(|| first(fields, "AN"))
                .unwrap_or_else(|| {
                    first(fields, "AU")
                        .or_else(|| first(fields, "A1"))
                        .unwrap_or("reference")
                        .split(',')
                        .next()
                        .unwrap_or("reference")
                        .trim()
                })
                .to_owned(),
        ),
    );
    if let Some(title) = first(fields, "TI").or_else(|| first(fields, "T1")) {
        out.insert("title".into(), inlines(title));
    }
    if let Some(title) = first(fields, "T2")
        .or_else(|| first(fields, "JF"))
        .or_else(|| first(fields, "JO"))
    {
        out.insert("container-title".into(), inlines(title));
    }
    if let Some(names) = names(fields, &["AU", "A1"]) {
        out.insert("author".into(), names);
    }
    if let Some(names) = names(fields, &["ED", "A2"]) {
        out.insert("editor".into(), names);
    }
    for (tag, key) in [
        ("PY", "issued"),
        ("Y1", "issued"),
        ("VL", "volume"),
        ("IS", "issue"),
        ("SP", "page"),
        ("PB", "publisher"),
        ("SN", "ISSN"),
        ("DO", "DOI"),
        ("UR", "URL"),
    ] {
        if !out.contains_key(key) {
            if let Some(value) = first(fields, tag) {
                out.insert(
                    key.into(),
                    if key == "issued" {
                        MetaValue::String(value.into())
                    } else {
                        inlines(value)
                    },
                );
            }
        }
    }
    if let (Some(start), Some(end)) = (first(fields, "SP"), first(fields, "EP")) {
        if start != end {
            out.insert("page".into(), inlines(&format!("{start}-{end}")));
        }
    }
    if let Some(keywords) = fields.get("KW") {
        if !keywords.is_empty() {
            out.insert(
                "keyword".into(),
                MetaValue::String(
                    keywords
                        .iter()
                        .rev()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
            );
        }
    }
    MetaValue::Map(out)
}

fn first<'a>(fields: &'a BTreeMap<String, Vec<String>>, tag: &str) -> Option<&'a str> {
    fields
        .get(tag)
        .and_then(|values| values.first())
        .map(String::as_str)
}
fn names(fields: &BTreeMap<String, Vec<String>>, tags: &[&str]) -> Option<MetaValue> {
    let values: Vec<_> = tags
        .iter()
        .filter_map(|tag| fields.get(*tag))
        .flatten()
        .collect();
    if values.is_empty() {
        return None;
    }
    let names = values
        .iter()
        .map(|value| {
            let value = value.trim();
            let (family, given) = value
                .split_once(',')
                .map_or((value, ""), |(family, given)| (family.trim(), given.trim()));
            let mut person = BTreeMap::new();
            person.insert("family".into(), MetaValue::String(family.into()));
            if !given.is_empty() {
                person.insert("given".into(), MetaValue::String(given.into()));
            }
            MetaValue::Map(person)
        })
        .collect();
    Some(MetaValue::List(names))
}
fn inlines(value: &str) -> MetaValue {
    MetaValue::Inlines(
        value
            .split_whitespace()
            .enumerate()
            .flat_map(|(index, word)| {
                let mut v = Vec::new();
                if index != 0 {
                    v.push(Inline::Space);
                }
                v.push(Inline::Str(word.to_owned()));
                v
            })
            .collect(),
    )
}
fn csl_type(kind: &str) -> &'static str {
    match kind.trim().to_ascii_uppercase().as_str() {
        "JOUR" | "MGZN" | "NEWS" => "article-journal",
        "BOOK" | "EBOOK" => "book",
        "CHAP" => "chapter",
        "CONF" | "CPAPER" => "paper-conference",
        "RPRT" => "report",
        "THES" => "thesis",
        "ELEC" | "WEB" => "webpage",
        _ => "article",
    }
}
