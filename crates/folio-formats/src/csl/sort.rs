//! Sorting of bibliography entries and of the items in a citation.

use super::budget::Budget;
use super::collation::{self, CollationKey};
use super::evaluate::{Cite, Entry, Evaluator, Mode};
use super::item::Date;
use super::locale::Locales;
use super::output::text_without_marks;
use super::style::{
    Area, Element, Format, Kind, NameForm, NameOptions, Names, SortKey, SortOrder, SortTarget,
    Style,
};
use std::cmp::Ordering;
use std::rc::Rc;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Key {
    Number(usize),
    Text(CollationKey),
}

/// Budget units for a byte of a sort key, which takes more room than text.
const KEY_BYTE: u64 = 48;

/// The keys of one entry. Missing variables sort last in either direction,
/// but a macro without output counts as empty text.
pub(super) fn keys(
    style: &Style,
    locales: &Locales,
    budget: &Budget,
    area: &Area,
    entry: &Entry,
) -> Result<Vec<Option<Key>>, String> {
    let cite = Cite::default();
    area.sort
        .iter()
        .map(|key| {
            let held = budget.held();
            let mut evaluator =
                Evaluator::new(style, locales, budget, entry, &cite, Mode::Sort, area);
            evaluator.names = area.sort_names.clone();
            let (key, size) = sort_key(evaluator, key)?;
            budget.release(held, size);
            Ok(key)
        })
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

/// A sort key and the budget units that it holds.
fn sort_key(mut evaluator: Evaluator<'_>, key: &SortKey) -> Result<(Option<Key>, u64), String> {
    evaluator.sort_names = key.names.clone();
    let entry = evaluator.entry;
    let budget = evaluator.budget;
    let (text, is_there) = match &key.target {
        SortTarget::Variable(name) if name == "citation-number" => {
            return Ok((Some(Key::Number(entry.number)), 0));
        }
        SortTarget::Variable(name) => {
            let text = if let Some(date) = entry.item.date(name) {
                sortable_date(date)
            } else if entry.item.names(name).is_some() {
                evaluator.sorts_variable = true;
                evaluator.sort_names = NameOptions::default();
                let names = Element {
                    kind: Kind::Names(Box::new(whole_names(name))),
                    format: Format::default(),
                    text: name.len(),
                };
                text_without_marks(&evaluator.element(&names).render(budget))
            } else {
                evaluator.value(name).unwrap_or_default()
            };
            // Names that show nothing sort as empty text, not as missing ones.
            let is_there = entry.item.names(name).is_some() || !text.is_empty();
            (text, is_there)
        }
        SortTarget::Macro(name) => {
            evaluator.sorts_macro = true;
            let element = Element {
                kind: Kind::Macro(name.clone()),
                format: Format::default(),
                text: name.len(),
            };
            let text = text_without_marks(&evaluator.element(&element).render(budget));
            (text, true)
        }
    };
    if let Some(error) = evaluator.error {
        return Err(error);
    }
    let size = text.len() as u64 * KEY_BYTE;
    budget.hold(size);
    budget.check()?;
    let language = &evaluator.locales.sort_language;
    let key = is_there.then(|| Key::Text(collation::key(&text, language)));
    Ok((key, size))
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
        substitute: Rc::default(),
        text: variable.len(),
    }
}

/// A date as digits that sort in time order, years before the common era
/// first.
fn sortable_date(date: &Date) -> String {
    // A date given as text has no time, but it is there: it comes first.
    if date.literal.is_some() {
        return "0".to_owned();
    }
    let ends = date.parts.iter().take(2).enumerate();
    // The open end of a range does not count.
    let ends = ends.filter(|(index, parts)| *index == 0 || !parts.is_empty());
    let texts = ends.map(|(_, parts)| {
        let part = |index: usize| parts.get(index).copied().unwrap_or(0);
        let year = part(0).clamp(-100_000, 800_000) + 100_000;
        let (month, day) = (part(1).clamp(0, 99), part(2).clamp(0, 99));
        format!("{year:06}{month:02}{day:02}")
    });
    texts.collect::<Vec<_>>().join("-")
}

/// A date as digits in a macro. Only the parts that the macro shows count:
/// the year, the month and the day.
pub(super) fn sortable_shown_date(date: &Date, wanted: [bool; 3]) -> String {
    let texts = date.parts.iter().take(2).map(|parts| {
        let part = |index: usize| parts.get(index).copied().filter(|_| wanted[index]);
        let season = date.season.filter(|_| wanted[1] && parts.len() < 2);
        let mut text = String::new();
        if let Some(year) = part(0) {
            // The first digit is higher than that of any month or day, so that
            // the end of a range comes after a more exact start.
            let year = year.clamp(-4_000_000, 4_999_999) + 5_000_000;
            text.push_str(&format!("{year:07}"));
        }
        let month = part(1).or(season.map(|season| season + 12));
        let rest = [month, part(2)].into_iter().flatten();
        for part in rest.filter(|part| *part != 0) {
            text.push_str(&format!("{:02}", part.clamp(0, 99)));
        }
        text
    });
    texts.collect::<Vec<_>>().join("-")
}
