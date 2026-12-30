//! CSL JSON bibliography reader.
//!
//! Reads a CSL JSON array (or an object with an `items` array) into the
//! document's `references` metadata exactly as Pandoc 3.14 does, plus the
//! `nocite` wildcard citation. No citation rendering takes place. Field
//! mappings, recovery behavior and limits are documented in
//! `docs/csljson-reader.md`.

use super::json::{self, Json};
use super::{date, markup};
use crate::extensions::Extensions;
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Document, Inline, MetaValue, QuoteType};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;
use unicode_width::UnicodeWidthChar;

const FORMAT: &str = "csljson";
/// Tab stop the reference uses when it expands tabs in text input.
const TAB_STOP: usize = 4;

pub struct CslJsonReader;

impl Reader for CslJsonReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let source = std::str::from_utf8(source)
            .map_err(|error| FormatError::new(FORMAT, format!("input is not UTF-8: {error}")))?;
        let mut document = read_references(source)?;
        if options.bibliography_language.is_none() {
            date::flatten_literals(&mut document);
        }
        let east_asian_line_breaks =
            Extensions::of_reader("csljson", options)?.has("east_asian_line_breaks");
        if east_asian_line_breaks {
            for value in document.metadata.values_mut() {
                remove_east_asian_line_breaks(value);
            }
        }
        Ok(document)
    }
}

/// Parse CSL JSON into a document whose metadata holds `references`.
pub fn read(source: &str) -> Result<Document, FormatError> {
    let mut document = read_references(source)?;
    date::flatten_literals(&mut document);
    Ok(document)
}

fn read_references(source: &str) -> Result<Document, FormatError> {
    let references = references(&normalize_source(source))
        .map_err(|message| FormatError::new(FORMAT, message))?;
    Ok(super::references_document(references))
}

/// Prepare text input the way the reference command line does before any
/// reader sees it: drop a byte-order mark and carriage returns, and expand
/// tabs to four-column stops. Tabs inside JSON strings therefore become spaces.
fn normalize_source(source: &str) -> String {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut normalized = String::with_capacity(source.len());
    let mut column = 0;
    for c in source.chars() {
        match c {
            '\r' => {}
            '\t' => {
                let width = TAB_STOP - column % TAB_STOP;
                normalized.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\n' => {
                normalized.push('\n');
                column = 0;
            }
            other => {
                normalized.push(other);
                column += 1;
            }
        }
    }
    normalized
}

fn references(source: &str) -> Result<Vec<BTreeMap<String, MetaValue>>, String> {
    let value = json::parse(source)?;
    let (items, base) = match &value {
        Json::Array(items) => (items, "$"),
        Json::Object(_) => match value.get("items") {
            Some(Json::Array(items)) => (items, "$.items"),
            Some(other) => {
                return Err(format!(
                    "Error in $.items: parsing [] failed, expected Array, but encountered {}",
                    other.type_name()
                ));
            }
            None => return Err("Error in $: key \"items\" not found".into()),
        },
        _ => return Err("expecting Object or Array".into()),
    };
    items
        .iter()
        .enumerate()
        .map(|(index, item)| reference(item, &format!("{base}[{index}]"), Text::Rich))
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum VariableKind {
    Date,
    Names,
    /// Kept as a plain string (identifiers and URLs).
    Plain,
    /// Read as CSL rich text.
    Rich,
}

/// Variables the reference knows; unknown variables are read leniently.
fn variable_kind(lowercase_name: &str) -> Option<VariableKind> {
    const DATES: [&str; 7] = [
        "accessed",
        "available-date",
        "container",
        "event-date",
        "issued",
        "original-date",
        "submitted",
    ];
    const NAMES: [&str; 27] = [
        "author",
        "chair",
        "collection-editor",
        "compiler",
        "composer",
        "container-author",
        "contributor",
        "curator",
        "director",
        "editor",
        "editor-translator",
        "editorial-director",
        "executive-producer",
        "guest",
        "host",
        "illustrator",
        "interviewer",
        "narrator",
        "organizer",
        "original-author",
        "performer",
        "producer",
        "recipient",
        "reviewed-author",
        "script-writer",
        "series-creator",
        "translator",
    ];
    const PLAIN: [&str; 6] = ["doi", "isbn", "issn", "pmcid", "pmid", "url"];
    const RICH: [&str; 60] = [
        "abstract",
        "annote",
        "archive",
        "archive-place",
        "archive_collection",
        "archive_location",
        "authority",
        "call-number",
        "chapter-number",
        "citation-key",
        "citation-label",
        "citation-number",
        "collection-number",
        "collection-title",
        "container-title",
        "container-title-short",
        "dimensions",
        "division",
        "edition",
        "event",
        "event-place",
        "event-title",
        "first-reference-note-number",
        "genre",
        "issue",
        "journalabbreviation",
        "jurisdiction",
        "keyword",
        "language",
        "license",
        "locator",
        "medium",
        "number",
        "number-of-pages",
        "number-of-volumes",
        "original-publisher",
        "original-publisher-place",
        "original-title",
        "page",
        "page-first",
        "part-number",
        "part-title",
        "printing-number",
        "publisher",
        "publisher-place",
        "references",
        "reviewed-genre",
        "reviewed-title",
        "scale",
        "section",
        "shorttitle",
        "source",
        "status",
        "supplement-number",
        "title",
        "title-short",
        "version",
        "volume",
        "volume-title",
        "year-suffix",
    ];
    if DATES.contains(&lowercase_name) {
        Some(VariableKind::Date)
    } else if NAMES.contains(&lowercase_name) {
        Some(VariableKind::Names)
    } else if PLAIN.contains(&lowercase_name) {
        Some(VariableKind::Plain)
    } else if RICH.contains(&lowercase_name) {
        Some(VariableKind::Rich)
    } else {
        None
    }
}

/// Variables keyed case-insensitively; each keeps the spelling it was given.
#[derive(Default)]
struct Variables(BTreeMap<String, (String, MetaValue)>);

impl Variables {
    /// Insert or replace, adopting the new spelling. The legacy aliases
    /// `journalAbbreviation` and `shortTitle` store `container-title-short`.
    fn set(&mut self, name: &str, value: MetaValue) {
        let lowercase = name.to_lowercase();
        let name = if lowercase == "journalabbreviation" || lowercase == "shorttitle" {
            "container-title-short"
        } else {
            name
        };
        self.0.insert(name.to_lowercase(), (name.to_owned(), value));
    }
}

/// Read one CSL item.
///
/// Among keys that are equal up to case, the first in code-point order is
/// kept. The kept keys are then applied in case-insensitive order, each
/// replacing any earlier value; variables embedded in `note` are applied at
/// the note's own position, so they override `id`, `author`, `DOI`, `issued`
/// and other keys sorting before "note" but yield to `title`, `type`, `URL`
/// and other keys sorting after it.
pub(super) fn reference(
    item: &Json,
    path: &str,
    style: Text,
) -> Result<BTreeMap<String, MetaValue>, String> {
    let Json::Object(members) = item else {
        return Err(format!(
            "Error in {path}: parsing Map failed, expected Object, but encountered {}",
            item.type_name()
        ));
    };
    let mut members: Vec<_> = members.iter().collect();
    members.sort_by(|left, right| left.0.cmp(&right.0));
    let mut kept = BTreeMap::new();
    for (key, value) in members {
        kept.entry(key.to_lowercase()).or_insert((key, value));
    }
    let mut id = String::new();
    let mut kind = None;
    let mut note = None;
    let mut variables = Variables::default();
    for (lowercase, (key, value)) in kept {
        match lowercase.as_str() {
            "id" => id = identifier_text(value, path)?,
            "type" => kind = Some(identifier_text(value, path)?),
            "note" => {
                let Json::String(text) = value else {
                    return Err(format!(
                        "Error in {path}: parsing Text failed, expected String, but encountered {}",
                        value.type_name()
                    ));
                };
                let fields = NoteFields::parse(text, path, style)?;
                if let Some(note_id) = fields.id {
                    id = note_id;
                }
                if fields.kind.is_some() {
                    kind = fields.kind;
                }
                for (name, value) in fields.variables {
                    variables.set(&name, value);
                }
                note = if fields.remainder.is_empty() {
                    fields.note
                } else {
                    Some(fields.remainder.to_owned())
                };
            }
            _ => {
                if let Some(value) = variable(&lowercase, value, path, style)? {
                    variables.set(key, value);
                }
            }
        }
    }
    let mut output: BTreeMap<String, MetaValue> = variables.0.into_values().collect();
    output.insert("id".into(), MetaValue::String(id));
    output.insert("type".into(), MetaValue::String(kind.unwrap_or_default()));
    if let Some(note) = note {
        output.insert("note".into(), MetaValue::String(note));
    }
    Ok(output)
}

fn identifier_text(value: &Json, path: &str) -> Result<String, String> {
    match value {
        Json::String(text) => Ok(text.clone()),
        Json::Number(number) => number.integral().map(|value| value.to_string()).ok_or_else(|| {
            format!(
                "Error in {path}: parsing Int failed, value is either floating or will cause over or underflow {number}"
            )
        }),
        other => Err(format!(
            "Error in {path}: expected String or Number, but encountered {}",
            other.type_name()
        )),
    }
}

/// Read one JSON variable; `Ok(None)` drops an unknown non-scalar variable.
fn variable(
    lowercase_name: &str,
    value: &Json,
    path: &str,
    style: Text,
) -> Result<Option<MetaValue>, String> {
    let kind = variable_kind(lowercase_name);
    match (kind, value) {
        (Some(VariableKind::Date), value) => Ok(Some(date::parse(value, path)?.metadata())),
        (Some(VariableKind::Names), value) => names(value, path).map(Some),
        (Some(VariableKind::Plain), Json::String(text)) => {
            Ok(Some(MetaValue::String(text.clone())))
        }
        (_, Json::String(text)) => rich_text(text, path, style).map(Some),
        (_, Json::Number(number)) => match number.integral() {
            Some(number) => Ok(Some(MetaValue::String(number.to_string()))),
            None => Err(format!(
                "Error in {path}: parsing Text failed, expected String, but encountered Number"
            )),
        },
        (None, _) => Ok(None),
        (Some(_), other) => Err(format!(
            "Error in {path}: expected String or Number, but encountered {}",
            other.type_name()
        )),
    }
}

/// How the text of an item is written.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Text {
    /// With the markup of CSL JSON.
    Rich,
    Literal,
}

fn rich_text(text: &str, path: &str, style: Text) -> Result<MetaValue, String> {
    if style == Text::Literal {
        return Ok(MetaValue::Inlines(super::text_inlines(text)));
    }
    markup::inlines(text).map(MetaValue::Inlines).map_err(|_| {
        format!(
            "Error in {path}: rich text markup is nested more than {} levels deep",
            markup::MAX_NESTING
        )
    })
}

fn names(value: &Json, path: &str) -> Result<MetaValue, String> {
    let Json::Array(names) = value else {
        return Err(format!(
            "Error in {path}: parsing [] failed, expected Array, but encountered {}",
            value.type_name()
        ));
    };
    names
        .iter()
        .enumerate()
        .map(|(index, name)| self::name(name, &format!("{path}[{index}]")))
        .collect::<Result<_, _>>()
        .map(MetaValue::List)
}

/// The text between quotation marks around a whole name part, which keep
/// particles in it from being recognized.
fn unquoted(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('"')?;
    if inner.is_empty() {
        return Some(inner);
    }
    inner.strip_suffix('"')
}

/// A name given as a plain string is a family name, whose lowercase words at
/// the start are a particle.
fn string_name(text: &str) -> MetaValue {
    let parts = |particle: Option<String>, family: String| {
        let mut parts = BTreeMap::from([("family".to_owned(), MetaValue::String(family))]);
        if let Some(particle) = particle {
            parts.insert(
                "non-dropping-particle".to_owned(),
                MetaValue::String(particle),
            );
        }
        MetaValue::Map(parts)
    };
    if let Some(inner) = unquoted(text) {
        return parts(None, inner.to_owned());
    }
    let words = text.split_whitespace().collect::<Vec<_>>();
    let is_particle = |word: &&&str| {
        let letters = word.trim_start_matches(['\'', '’']);
        letters.starts_with(char::is_lowercase) && !letters.contains(char::is_uppercase)
    };
    let particles = words.iter().take_while(is_particle).count();
    if particles == words.len() {
        return parts(None, text.trim().to_owned());
    }
    if particles > 0 {
        return parts(
            Some(words[..particles].join(" ")),
            words[particles..].join(" "),
        );
    }
    // A particle may also be joined to the name, as in `d'Arc` or `al-Said`.
    let joint = words[0].find(['\'', '’', '-']).filter(|joint| {
        let particle = &words[0][..*joint];
        !particle.is_empty() && particle.chars().all(char::is_lowercase)
    });
    match joint {
        Some(joint) => {
            let joint = joint + words[0][joint..].chars().next().map_or(0, char::len_utf8);
            let (particle, _) = words[0].split_at(joint);
            let family = words.join(" ")[joint..].to_owned();
            parts(Some(particle.to_owned()), family)
        }
        None => parts(None, text.trim().to_owned()),
    }
}

fn name(value: &Json, path: &str) -> Result<MetaValue, String> {
    match value {
        Json::String(text) => {
            return Ok(string_name(text));
        }
        Json::Object(_) => {}
        other => {
            return Err(format!(
                "Error in {path}: parsing Name failed, expected Object, but encountered {}",
                other.type_name()
            ));
        }
    }
    let mut output = BTreeMap::new();
    for part in [
        "family",
        "given",
        "dropping-particle",
        "non-dropping-particle",
        "suffix",
        "literal",
    ] {
        match value.get(part) {
            None | Some(Json::Null) => {}
            Some(Json::String(text)) => {
                let text = match part {
                    "family" | "given" => unquoted(text).unwrap_or(text),
                    _ => text,
                };
                output.insert(part.to_owned(), MetaValue::String(text.replace('\'', "’")));
            }
            Some(other) => {
                return Err(format!(
                    "Error in {path}.{part}: parsing Text failed, expected String, but encountered {}",
                    other.type_name()
                ));
            }
        }
    }
    for flag in ["comma-suffix", "static-ordering"] {
        let enabled = match value.get(flag) {
            None | Some(Json::Null) => false,
            Some(Json::Bool(value)) => *value,
            Some(Json::String(text)) => text == "true",
            Some(Json::Number(number)) => number.integral() == Some(1),
            Some(other) => {
                return Err(format!(
                    "Error in {path}: expected Bool, but encountered {}",
                    other.type_name()
                ));
            }
        };
        if enabled {
            output.insert(flag.to_owned(), MetaValue::Bool(true));
        }
    }
    Ok(MetaValue::Map(output))
}

/// Variables embedded at the start of a `note`, as `{:name: value}` or
/// `name: value` lines, and the note text that follows them.
struct NoteFields<'a> {
    id: Option<String>,
    kind: Option<String>,
    note: Option<String>,
    /// In application order; repeated scalar fields keep the last value.
    variables: Vec<(String, MetaValue)>,
    remainder: &'a str,
}

impl<'a> NoteFields<'a> {
    fn parse(note: &'a str, path: &str, style: Text) -> Result<Self, String> {
        let mut fields = NoteFields {
            id: None,
            kind: None,
            note: None,
            variables: Vec::new(),
            remainder: note,
        };
        // Repeated name fields accumulate under the first spelling.
        let mut names: BTreeMap<String, (String, Vec<MetaValue>)> = BTreeMap::new();
        while let Some((name, value, rest)) = note_field(fields.remainder) {
            fields.remainder = rest;
            let lowercase = name.to_lowercase();
            let value = match lowercase.as_str() {
                "id" => {
                    fields.id = Some(value.to_owned());
                    continue;
                }
                "type" => {
                    fields.kind = Some(value.to_owned());
                    continue;
                }
                "note" => {
                    fields.note = Some(value.to_owned());
                    continue;
                }
                _ => match variable_kind(&lowercase) {
                    Some(VariableKind::Names) => {
                        names
                            .entry(lowercase)
                            .or_insert_with(|| (name.to_owned(), Vec::new()))
                            .1
                            .push(note_name(value));
                        continue;
                    }
                    Some(VariableKind::Date) => date::parse_raw(value).metadata(),
                    Some(VariableKind::Plain) => MetaValue::String(value.to_owned()),
                    _ => rich_text(value, path, style)?,
                },
            };
            fields.variables.push((name.to_owned(), value));
        }
        fields.variables.extend(
            names
                .into_values()
                .map(|(name, values)| (name, MetaValue::List(values))),
        );
        Ok(fields)
    }
}

/// One leading note field: `(name, trimmed value, rest of the note)`.
fn note_field(text: &str) -> Option<(&str, &str, &str)> {
    if let Some(braced) = text.strip_prefix("{:") {
        if let Some((name, after_name)) = note_field_name(braced) {
            if let Some(value) = after_name.strip_prefix(':') {
                if let Some(close) = value.find('}') {
                    return Some((name, value[..close].trim(), &value[close + 1..]));
                }
            }
        }
    }
    let (name, after_name) = note_field_name(text)?;
    let value = after_name.strip_prefix(':')?;
    let end = value.find('\n').unwrap_or(value.len());
    let rest = &value[end..];
    Some((
        name,
        value[..end].trim(),
        rest.strip_prefix('\n').unwrap_or(rest),
    ))
}

fn note_field_name(text: &str) -> Option<(&str, &str)> {
    let end = text
        .find(|c: char| !(c.is_alphabetic() || c == '-'))
        .unwrap_or(text.len());
    (end > 0).then(|| text.split_at(end))
}

/// A note name is `family || given`; only the first two parts are used.
fn note_name(value: &str) -> MetaValue {
    let mut parts = value.split("||");
    let mut output = BTreeMap::new();
    output.insert(
        "family".to_owned(),
        MetaValue::String(parts.next().unwrap_or_default().trim().to_owned()),
    );
    if let Some(given) = parts.next() {
        output.insert(
            "given".to_owned(),
            MetaValue::String(given.trim().to_owned()),
        );
    }
    MetaValue::Map(output)
}

/// Pandoc's `east_asian_line_breaks` pass: drop a soft break between two
/// inlines whose adjoining characters are both East Asian wide.
fn remove_east_asian_line_breaks(value: &mut MetaValue) {
    match value {
        MetaValue::Map(values) => values.values_mut().for_each(remove_east_asian_line_breaks),
        MetaValue::List(values) => values.iter_mut().for_each(remove_east_asian_line_breaks),
        MetaValue::Inlines(inlines) => remove_inline_breaks(inlines),
        MetaValue::Bool(_) | MetaValue::String(_) | MetaValue::Blocks(_) => {}
    }
}

fn remove_inline_breaks(inlines: &mut Vec<Inline>) {
    for inline in inlines.iter_mut() {
        match inline {
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => remove_inline_breaks(children),
            _ => {}
        }
    }
    let is_wide = |c: Option<char>| c.and_then(UnicodeWidthChar::width) == Some(2);
    for index in (0..inlines.len().saturating_sub(2)).rev() {
        if inlines[index + 1] == Inline::SoftBreak
            && is_wide(stringify(&inlines[index]).chars().next_back())
            && is_wide(stringify(&inlines[index + 2]).chars().next())
        {
            inlines.remove(index + 1);
        }
    }
}

fn stringify(inline: &Inline) -> String {
    let mut text = String::new();
    push_plain_text(inline, &mut text);
    text
}

fn push_plain_text(inline: &Inline, text: &mut String) {
    match inline {
        Inline::Str(value) | Inline::Code(_, value) | Inline::Math(_, value) => {
            text.push_str(value)
        }
        Inline::Space | Inline::SoftBreak | Inline::LineBreak => text.push(' '),
        Inline::Quoted(kind, children) => {
            let (open, close) = match kind {
                QuoteType::SingleQuote => ('‘', '’'),
                QuoteType::DoubleQuote => ('“', '”'),
            };
            text.push(open);
            children
                .iter()
                .for_each(|child| push_plain_text(child, text));
            text.push(close);
        }
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Cite(_, children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _)
        | Inline::Span(_, children) => children
            .iter()
            .for_each(|child| push_plain_text(child, text)),
        Inline::RawInline(..) | Inline::Note(_) => {}
    }
}
