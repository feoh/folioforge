//! RIS bibliography reader.
//!
//! A record is a run of tagged lines closed by `ER`. Its fields become one
//! CSL item in the document's `references` metadata. Where a tag, or several
//! tags for one variable, occur more than once, the first one counts.

use crate::bib::person_name;
use crate::csl::date::CslDate;
use crate::csl::{disambiguate_ids, references_document, text_inlines};
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Document, MetaValue};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;
use std::fmt;

pub struct RisReader;

impl Reader for RisReader {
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

type Field<'a> = (&'a str, &'a str);

/// Parse RIS bibliography data to a document with CSL-shaped references.
///
/// Blank lines may follow a record but not start one or occur inside it.
pub fn read(input: &str) -> Result<Document, RisError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut references = Vec::new();
    let mut record: Vec<Field> = Vec::new();
    let mut open = false;
    let mut lines = input.lines().enumerate().peekable();
    while let Some((index, line)) = lines.next() {
        let error = |message: &str| RisError {
            line: index + 1,
            message: message.to_owned(),
        };
        if !open && line.trim().is_empty() {
            if lines.all(|(_, line)| line.trim().is_empty()) {
                break;
            }
            return Err(error("blank line before the first record"));
        }
        let (tag, value) = field(line).ok_or_else(|| {
            error("unexpected line; expected a two-character tag, a hyphen and a value")
        })?;
        open = tag != "ER";
        if open {
            record.push((tag, value));
            continue;
        }
        references.push(reference(&record));
        record.clear();
        while lines.next_if(|(_, line)| line.trim().is_empty()).is_some() {}
    }
    if open {
        return Err(RisError {
            line: input.lines().count() + 1,
            message: "unexpected '\\n'; the last record has no ER".into(),
        });
    }
    disambiguate_ids(&mut references);
    Ok(references_document(references))
}

fn field(line: &str) -> Option<Field<'_>> {
    let is_tag = |byte: u8| byte.is_ascii_uppercase() || byte.is_ascii_digit();
    let is_space = |ch: char| ch == ' ' || ch == '\t';
    let bytes = line.as_bytes();
    if bytes.len() < 2 || !is_tag(bytes[0]) || !is_tag(bytes[1]) {
        return None;
    }
    let (tag, rest) = line.split_at(2);
    let value = rest
        .strip_prefix(is_space)?
        .trim_start_matches(is_space)
        .strip_prefix('-')?;
    (value.is_empty() || value.starts_with(is_space)).then(|| (tag, value.trim()))
}

fn reference(record: &[Field]) -> BTreeMap<String, MetaValue> {
    let mut variables = BTreeMap::new();
    let mut names: BTreeMap<&str, Vec<MetaValue>> = BTreeMap::new();
    let mut page: Option<String> = None;
    let mut keywords: Vec<&str> = Vec::new();
    let mut author_ids: Vec<&str> = Vec::new();
    let mut date_ids = String::new();
    let mut id = None;
    for (tag, value) in record {
        let variable = match *tag {
            "TY" => {
                variables
                    .entry("type".to_owned())
                    .or_insert_with(|| MetaValue::String(csl_type(value).to_owned()));
                continue;
            }
            "ID" => {
                id.get_or_insert(*value);
                continue;
            }
            "AU" | "A1" | "A2" | "ED" => {
                let role = if matches!(*tag, "AU" | "A1") {
                    author_ids.push(value.split([',', ' ']).next().unwrap_or_default());
                    "author"
                } else {
                    "editor"
                };
                names.entry(role).or_default().push(person_name(value));
                continue;
            }
            "KW" => {
                keywords.push(value);
                continue;
            }
            "PY" | "Y1" => {
                date_ids.push('_');
                date_ids.push_str(value);
                variables
                    .entry("issued".to_owned())
                    .or_insert_with(|| MetaValue::String(issued(value)));
                continue;
            }
            "SP" | "EP" => continue,
            "AB" => "abstract",
            "BT" | "JF" | "JO" | "T2" => "container-title",
            "CT" | "TI" | "T1" => "title",
            "DO" => "DOI",
            "ET" => "edition",
            "IS" => "issue",
            "LA" => "language",
            "LK" | "UR" => "url",
            "NV" => "number-of-volumes",
            "PB" => "publisher",
            "PP" => "publisher-place",
            "SN" => "ISSN",
            "VL" => "volume",
            _ => continue,
        };
        variables
            .entry(variable.to_owned())
            .or_insert_with(|| MetaValue::Inlines(text_inlines(value)));
    }
    for (tag, value) in record.iter().rev() {
        page = match (*tag, page) {
            ("SP", rest) => Some(format!("{value}{}", rest.unwrap_or_default())),
            ("EP", None) => Some(format!("-{value}")),
            ("EP", Some(rest)) => Some(format!("{value}-{rest}")),
            (_, page) => page,
        };
    }
    if let Some(page) = page {
        variables.insert("page".to_owned(), MetaValue::Inlines(text_inlines(&page)));
    }
    if !keywords.is_empty() {
        keywords.reverse();
        variables.insert("keyword".to_owned(), MetaValue::String(keywords.join(", ")));
    }
    for (role, people) in names {
        variables.insert(role.to_owned(), MetaValue::List(people));
    }
    let id = match id {
        Some(id) if !id.is_empty() => id.to_owned(),
        _ => format!("{}{date_ids}", author_ids.join("_")),
    };
    variables.insert("id".to_owned(), MetaValue::String(id));
    variables
        .entry("type".to_owned())
        .or_insert_with(|| MetaValue::String(String::new()));
    variables
}

/// Only a bare year is understood; other dates are kept as they are.
fn issued(value: &str) -> String {
    match value.parse::<i64>() {
        Ok(year) if !value.starts_with('+') => CslDate {
            parts: vec![vec![year]],
            ..CslDate::default()
        }
        .render(),
        _ => value.to_owned(),
    }
}

fn csl_type(kind: &str) -> &'static str {
    match kind {
        "ABST" | "EJOUR" | "SER" => "article",
        "ADVS" | "MPCT" => "motion-picture",
        "AGGR" | "DATA" | "DBASE" => "dataset",
        "ANCIENT" | "BOOK" | "CLSWK" | "DICT" | "EBOOK" | "EDBOOK" => "book",
        "ART" | "CHART" | "SLIDE" | "VIDEO" => "graphic",
        "BILL" | "UNBILL" => "bill",
        "BLOG" => "post-weblog",
        "CASE" | "LEGAL" => "legal_case",
        "CHAP" | "ECHAP" => "chapter",
        "COMP" => "program",
        "CONF" | "CPAPER" => "paper-conference",
        "CTLG" => "catalog",
        "ENCYC" => "entry-encyclopedia",
        "EQUA" | "FIGURE" => "figure",
        "GEN" => "entry",
        "GOVDOC" | "GRANT" | "HEAR" | "RPRT" | "STAND" => "report",
        "ICOMM" | "PCOMM" => "personal_communication",
        "INPR" | "JFULL" | "JOUR" => "article-journal",
        "MANSCPT" => "manuscript",
        "MAP" => "map",
        "MGZN" => "article-magazine",
        "MULTI" | "WEB" => "webpage",
        "MUSIC" | "SOUND" => "musical_score",
        "NEWS" => "article-newspaper",
        "PAMP" => "pamphlet",
        "PAT" => "patent",
        "STAT" => "legislation",
        "THES" => "thesis",
        "UNPB" => "unpublished",
        _ => "misc",
    }
}
