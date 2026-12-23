//! Sorting of bibliography entries and of the items in a citation.

use super::collation::{self, CollationKey};
use super::evaluate::{Cite, Entry, Evaluator, Mode};
use super::item::Date;
use super::locale::Locales;
use super::style::{
    Area, Element, Format, Kind, NameForm, NameOptions, Names, SortKey, SortOrder, SortTarget,
    Style,
};
use folio_core::model::Inline;
use std::cmp::Ordering;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Key {
    Number(usize),
    Text(CollationKey),
}

/// The keys of one entry. Missing variables sort last in either direction,
/// but a macro without output counts as empty text.
pub(super) fn keys(
    style: &Style,
    locales: &Locales,
    area: &Area,
    entry: &Entry,
    cite: &Cite,
) -> Result<Vec<Option<Key>>, String> {
    area.sort
        .iter()
        .map(|key| sort_key(style, locales, area, entry, cite, key))
        .collect()
}

pub(super) fn compare(area: &Area, left: &[Option<Key>], right: &[Option<Key>]) -> Ordering {
    for ((key, left), right) in area.sort.iter().zip(left).zip(right) {
        let order = match (left, right) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(left), Some(right)) => {
                let order = match (left, right) {
                    (Key::Number(left), Key::Number(right)) => left.cmp(right),
                    (Key::Text(left), Key::Text(right)) => left.cmp(right),
                    (Key::Number(_), Key::Text(_)) => Ordering::Less,
                    (Key::Text(_), Key::Number(_)) => Ordering::Greater,
                };
                if key.descending {
                    order.reverse()
                } else {
                    order
                }
            }
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    Ordering::Equal
}

fn sort_key(
    style: &Style,
    locales: &Locales,
    area: &Area,
    entry: &Entry,
    cite: &Cite,
    key: &SortKey,
) -> Result<Option<Key>, String> {
    let mut evaluator = Evaluator::new(style, locales, entry, cite, Mode::Sort, area);
    evaluator.sort_names = key.names.clone();
    let text = match &key.target {
        SortTarget::Variable(name) if name == "citation-number" => {
            return Ok(Some(Key::Number(entry.number)));
        }
        SortTarget::Variable(name) => {
            if let Some(date) = entry.item.date(name) {
                sortable_date(date, 3)
            } else if entry.item.names(name).is_some() {
                let names = Element {
                    kind: Kind::Names(Box::new(whole_names(name))),
                    format: Format::default(),
                };
                plain(&evaluator.element(&names).render())
            } else {
                evaluator.value(name).unwrap_or_default()
            }
        }
        SortTarget::Macro(name) => {
            let element = Element {
                kind: Kind::Macro(name.clone()),
                format: Format::default(),
            };
            let text = plain(&evaluator.element(&element).render());
            return match evaluator.error {
                Some(error) => Err(error),
                None => Ok(Some(Key::Text(collation::key(&text, &locales.language)))),
            };
        }
    };
    if let Some(error) = evaluator.error {
        return Err(error);
    }
    Ok((!text.is_empty()).then(|| Key::Text(collation::key(&text, &locales.language))))
}

/// Text without the marks that formatted quotations would get.
fn plain(inlines: &[Inline]) -> String {
    let mut text = String::new();
    for inline in inlines {
        match inline {
            Inline::Quoted(_, children) => text.push_str(&plain(children)),
            other => match super::output::children(other) {
                Some(children) => text.push_str(&plain(children)),
                None => {
                    text.push_str(&crate::layout::blocks::stringify(std::slice::from_ref(
                        other,
                    )));
                }
            },
        }
    }
    text
}

fn whole_names(variable: &str) -> Names {
    Names {
        variables: vec![variable.to_owned()],
        options: NameOptions {
            form: Some(NameForm::Long),
            sort_order: Some(SortOrder::All),
            et_al_min: Some(0),
            ..NameOptions::default()
        },
        has_name: true,
        name_format: Format::default(),
        family: None,
        given: None,
        et_al: None,
        label: None,
        label_first: false,
        substitute: Vec::new(),
    }
}

/// A date as digits that sort in time order, years before the common era
/// first.
pub(super) fn sortable_date(date: &Date, precision: usize) -> String {
    if date.parts.is_empty() {
        return date.literal.clone().unwrap_or_default();
    }
    date.parts
        .iter()
        .take(2)
        .map(|parts| {
            let part = |index: usize| parts.get(index).copied().unwrap_or(0);
            let year = part(0).clamp(-100_000, 800_000) + 100_000;
            let mut text = format!("{year:06}");
            for index in 1..precision {
                text.push_str(&format!("{:02}", part(index).clamp(0, 99)));
            }
            text
        })
        .collect::<Vec<_>>()
        .join("-")
}
