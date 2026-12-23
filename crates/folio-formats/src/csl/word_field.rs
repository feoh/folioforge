//! Citations that Zotero and Mendeley keep as CSL JSON in Word fields.
use super::json::{self, Json};
use super::reader::{Text, reference};
use super::text_inlines;
use folio_core::model::{Citation, CitationMode, MetaValue};
use std::collections::BTreeMap;

pub(crate) type Reference = BTreeMap<String, MetaValue>;

/// The citation in a field and the items it describes, or nothing if the
/// field is not readable.
pub(crate) fn word_field_citation(source: &str) -> Option<(Vec<Citation>, Vec<Reference>)> {
    let field = json::parse(source).ok()?;
    let Json::Array(items) = field.get("citationItems")? else {
        return None;
    };
    let mut citations = Vec::new();
    let mut references = Vec::new();
    for item in items {
        let mut id = scalar(item.get("id")?)?;
        if let Some(data) = item.get("itemData") {
            data.get("id")?;
            let mut reference = reference(data, "$", Text::Literal).ok()?;
            if let Some(Json::String(key)) = data.get("citation-key") {
                id.clone_from(key);
                reference.insert("id".into(), MetaValue::String(key.clone()));
            }
            references.push(reference);
        }
        let text = |name: &str| match item.get(name) {
            None | Some(Json::Null) => Some(String::new()),
            Some(value) => scalar(value),
        };
        let is_set = |name: &str| matches!(item.get(name), Some(Json::Bool(true)));
        citations.push(word_citation(
            id,
            &text("prefix")?,
            &format!("{} ", text("label")?),
            &text("locator")?,
            &text("suffix")?,
            if is_set("author-only") {
                CitationMode::AuthorInText
            } else if is_set("suppress-author") {
                CitationMode::SuppressAuthor
            } else {
                CitationMode::NormalCitation
            },
        ));
    }
    Some((citations, references))
}

/// A citation whose locator goes in front of its suffix.
pub(crate) fn word_citation(
    id: String,
    prefix: &str,
    label: &str,
    locator: &str,
    suffix: &str,
    mode: CitationMode,
) -> Citation {
    let suffix = if locator.is_empty() {
        suffix.to_owned()
    } else {
        format!(", {}{locator} {suffix}", label.trim_start())
    };
    Citation {
        id,
        prefix: text_inlines(prefix),
        suffix: text_inlines(&suffix),
        mode,
        note_number: 0,
        hash: 0,
    }
}

fn scalar(value: &Json) -> Option<String> {
    match value {
        Json::String(text) => Some(text.clone()),
        Json::Number(number) => Some(match number.integral() {
            Some(number) => number.to_string(),
            None => number.to_string(),
        }),
        _ => None,
    }
}
