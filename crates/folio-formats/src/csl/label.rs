//! The `citation-label` variable, such as `Doe99` or `DRS01`.

use super::item::Item;

/// How much text [`label`] looks at.
pub(super) fn text_size(item: &Item) -> usize {
    let own = match item.variables.get("citation-label") {
        Some(super::item::Variable::Text(text)) => text.len(),
        _ => 0,
    };
    let names = item.all_names().next().unwrap_or_default();
    let family = names
        .iter()
        .map(|name| 1 + name.family.as_ref().map_or(0, String::len));
    own + family.sum::<usize>()
}

/// The label, or nothing when the names it would use have no family name.
pub(super) fn label(item: &Item) -> Option<String> {
    if let Some(label) = item.variables.get("citation-label") {
        return Some(match label {
            super::item::Variable::Text(text) => text.clone(),
            super::item::Variable::Rich(inlines) => crate::layout::blocks::stringify(inlines),
            _ => String::new(),
        });
    }
    let names = item.all_names().next().unwrap_or_default();
    let family = names
        .iter()
        .map(|name| name.family.as_deref().unwrap_or_default())
        .collect::<Vec<_>>();
    let take = match family.len() {
        1 => 4,
        2 | 3 => 2,
        _ => 1,
    };
    let mut label = family
        .iter()
        .take(4)
        .flat_map(|name| name.chars().filter(|c| c.is_alphanumeric()).take(take))
        .collect::<String>();
    if family.is_empty() {
        label.push_str("Xyz");
    }
    if let Some(year) = item
        .date("issued")
        .and_then(|date| date.parts.first()?.first().copied())
    {
        label.push_str(&format!("{:02}", year.unsigned_abs() % 100));
    }
    (!label.is_empty()).then_some(label)
}
