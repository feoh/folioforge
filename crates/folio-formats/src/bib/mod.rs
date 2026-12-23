//! Partial BibTeX and BibLaTeX bibliography writers, and the readers in
//! [`reader`].
//!
//! Both writers read CSL items from the document's typed `references`
//! metadata. Neither direction renders citations.

mod compose;
mod latex;
mod names;
mod parse;
mod reader;
mod reference;
mod sentence_case;

pub use reader::{BiblatexReader, BibtexReader};

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Inline, MetaValue};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;

/// A person in plain text, as `First von Last`, `von Last, First` or
/// `von Last, Jr, First`.
pub(crate) fn person_name(text: &str) -> MetaValue {
    names::plain_name(text)
}

#[derive(Clone, Copy)]
enum Profile {
    Bibtex,
    Biblatex,
}

pub struct BibtexWriter;
pub struct BiblatexWriter;

impl Writer for BibtexWriter {
    fn write(
        &self,
        document: &folio_core::model::Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        write_bibliography(document, Profile::Bibtex, sink)
    }
}

impl Writer for BiblatexWriter {
    fn write(
        &self,
        document: &folio_core::model::Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        write_bibliography(document, Profile::Biblatex, sink)
    }
}

fn write_bibliography(
    document: &folio_core::model::Document,
    profile: Profile,
    sink: &mut dyn ArtifactSink,
) -> Result<(), FormatError> {
    let mut output = String::new();
    if let Some(MetaValue::List(references)) = document.metadata.get("references") {
        for reference in references {
            let MetaValue::Map(fields) = reference else {
                continue;
            };
            write_entry(fields, profile, &mut output);
        }
    }
    sink.write_main(output.as_bytes())
        .map_err(|error| FormatError::new("bib", format!("failed writing output: {error}")))
}

fn write_entry(fields: &BTreeMap<String, MetaValue>, profile: Profile, output: &mut String) {
    let Some(id) = field_text(fields, "id") else {
        return;
    };
    let csl_type = field_text(fields, "type").unwrap_or_else(|| "article".to_owned());
    let entry_type = entry_type(&csl_type);
    let mut entries = Vec::new();

    if let Some(value) = names_field(fields.get("author")) {
        entries.push(("author", value));
    }
    if let Some(value) = names_field(fields.get("editor")) {
        entries.push(("editor", value));
    }
    if let Some(value) = field_text(fields, "title") {
        entries.push(("title", protect_title(&value)));
    }
    if let Some(value) = container_title(fields, &csl_type) {
        entries.push(value);
    }
    for (key, output_name) in [
        ("volume", "volume"),
        ("issue", "number"),
        ("page", "pages"),
        ("publisher", "publisher"),
    ] {
        if let Some(value) = field_text(fields, key) {
            entries.push((output_name, tex_escape(&value)));
        }
    }
    if let Some(value) = field_text(fields, "publisher-place") {
        entries.push(("address", tex_escape(&value)));
    }
    if let Some(value) = field_text(fields, "edition") {
        entries.push(("edition", tex_escape(&value)));
    }
    if let Some(dates) = date_fields(fields.get("issued"), profile) {
        entries.extend(dates);
    }

    output.push('@');
    output.push_str(entry_type);
    output.push('{');
    output.push_str(&tex_escape(&id));
    if !entries.is_empty() {
        output.push_str(",\n");
        for (index, (name, value)) in entries.iter().enumerate() {
            output.push_str("  ");
            output.push_str(name);
            output.push_str(" = {");
            output.push_str(value);
            output.push('}');
            if index + 1 < entries.len() {
                output.push(',');
            }
            output.push('\n');
        }
    } else {
        output.push('\n');
    }
    output.push_str("}\n");
}

fn entry_type(csl_type: &str) -> &'static str {
    match csl_type {
        "article-journal" | "article-magazine" | "article-newspaper" => "article",
        "book" => "book",
        "chapter" => "incollection",
        "paper-conference" => "inproceedings",
        "report" => "techreport",
        "thesis" => "phdthesis",
        "manuscript" => "unpublished",
        _ => "misc",
    }
}

fn container_title(
    fields: &BTreeMap<String, MetaValue>,
    csl_type: &str,
) -> Option<(&'static str, String)> {
    let title = field_text(fields, "container-title")?;
    let name = match csl_type {
        "article-journal" | "article-magazine" | "article-newspaper" => "journal",
        "paper-conference" | "chapter" => "booktitle",
        _ => return None,
    };
    Some((name, tex_escape(&title)))
}

fn field_text(fields: &BTreeMap<String, MetaValue>, key: &str) -> Option<String> {
    fields.get(key).and_then(meta_text)
}

fn meta_text(value: &MetaValue) -> Option<String> {
    match value {
        MetaValue::String(value) => Some(value.clone()),
        MetaValue::Inlines(inlines) => Some(inline_text(inlines)),
        _ => None,
    }
}

fn inline_text(inlines: &[Inline]) -> String {
    let mut output = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                output.push_str(text)
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => output.push(' '),
            Inline::RawInline(_, text) => output.push_str(text),
            Inline::Note(_) => {}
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
            | Inline::Span(_, children) => output.push_str(&inline_text(children)),
        }
    }
    output
}

fn names_field(value: Option<&MetaValue>) -> Option<String> {
    let MetaValue::List(names) = value? else {
        return None;
    };
    let names = names.iter().filter_map(name_text).collect::<Vec<_>>();
    (!names.is_empty()).then(|| names.join(" and "))
}

fn name_text(value: &MetaValue) -> Option<String> {
    let MetaValue::Map(fields) = value else {
        return None;
    };
    if let Some(literal) = field_text(fields, "literal") {
        return Some(format!("{{{}}}", tex_escape(&literal)));
    }
    let given = field_text(fields, "given").unwrap_or_default();
    let family = field_text(fields, "family").unwrap_or_default();
    let particle = field_text(fields, "non-dropping-particle")
        .or_else(|| field_text(fields, "dropping-particle"))
        .unwrap_or_default();
    let suffix = field_text(fields, "suffix").unwrap_or_default();
    let mut family_part = String::new();
    if !particle.is_empty() {
        family_part.push_str(&particle);
        family_part.push(' ');
    }
    family_part.push_str(&family);
    if !suffix.is_empty() {
        family_part.push(' ');
        family_part.push_str(&suffix);
    }
    let family_part = tex_escape(&family_part);
    let given = tex_escape(&given);
    match (family_part.is_empty(), given.is_empty()) {
        (true, true) => None,
        (true, false) => Some(given),
        (false, true) => Some(family_part),
        (false, false) => Some(format!("{family_part}, {given}")),
    }
}

fn protect_title(title: &str) -> String {
    let mut output = String::new();
    for (index, token) in title.split_whitespace().enumerate() {
        if index > 0 {
            output.push(' ');
        }
        let first_letter = token.chars().find(|ch| ch.is_alphabetic());
        let protect = index > 0 && first_letter.is_some_and(char::is_uppercase);
        if protect {
            output.push('{');
        }
        output.push_str(&tex_escape(token));
        if protect {
            output.push('}');
        }
    }
    output
}

fn tex_escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => output.push_str("\\textbackslash{}"),
            '{' => output.push_str("\\{"),
            '}' => output.push_str("\\}"),
            '#' => output.push_str("\\#"),
            '$' => output.push_str("\\$"),
            '%' => output.push_str("\\%"),
            '&' => output.push_str("\\&"),
            '_' => output.push_str("\\_"),
            '~' => output.push_str("\\textasciitilde{}"),
            '^' => output.push_str("\\textasciicircum{}"),
            _ => output.push(ch),
        }
    }
    output
}

fn date_fields(value: Option<&MetaValue>, profile: Profile) -> Option<Vec<(&'static str, String)>> {
    let MetaValue::Map(issued) = value? else {
        return None;
    };
    let MetaValue::List(parts) = issued.get("date-parts")? else {
        return None;
    };
    let dates = parts.iter().filter_map(date_part).collect::<Vec<_>>();
    let first = dates.first()?;
    match profile {
        Profile::Biblatex => {
            let mut value = iso_date(first);
            if let Some(end) = dates.get(1) {
                value.push('/');
                value.push_str(&iso_date(end));
            }
            Some(vec![("date", value)])
        }
        Profile::Bibtex => {
            let mut result = vec![("year", first.first()?.clone())];
            if let Some(end) = dates.get(1) {
                if let Some(end_year) = end.first()
                    && end_year != &first[0]
                {
                    result[0].1.push_str("--");
                    result[0].1.push_str(end_year);
                }
            }
            if let Some(month) = first.get(1) {
                let mut month_label = month_name(month).unwrap_or_else(|| month.clone());
                if let Some(end_month) = dates.get(1).and_then(|date| date.get(1))
                    && end_month != month
                {
                    month_label.push_str("--");
                    month_label
                        .push_str(&month_name(end_month).unwrap_or_else(|| end_month.clone()));
                }
                result.push(("month", month_label));
            }
            Some(result)
        }
    }
}

fn date_part(value: &MetaValue) -> Option<Vec<String>> {
    let MetaValue::List(parts) = value else {
        return None;
    };
    Some(parts.iter().filter_map(meta_text).collect())
}

fn iso_date(parts: &[String]) -> String {
    match parts {
        [year] => year.clone(),
        [year, month] => format!("{year}-{}", pad_component(month)),
        [year, month, day, ..] => format!("{year}-{}-{}", pad_component(month), pad_component(day)),
        [] => String::new(),
    }
}

fn pad_component(value: &str) -> String {
    match value.parse::<u8>() {
        Ok(value) => format!("{value:02}"),
        Err(_) => value.to_owned(),
    }
}

fn month_name(month: &str) -> Option<String> {
    let month = month.parse::<u8>().ok()?;
    Some(
        match month {
            1 => "jan",
            2 => "feb",
            3 => "mar",
            4 => "apr",
            5 => "may",
            6 => "jun",
            7 => "jul",
            8 => "aug",
            9 => "sep",
            10 => "oct",
            11 => "nov",
            12 => "dec",
            _ => return None,
        }
        .to_owned(),
    )
}
