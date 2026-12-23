//! The `citation-label` variable, such as `Doe99` or `DRS01`.

use super::item::Item;

pub(super) fn label(item: &Item) -> String {
    if let Some(label) = item.variables.get("citation-label") {
        return match label {
            super::item::Variable::Text(text) => text.clone(),
            super::item::Variable::Rich(inlines) => crate::layout::blocks::stringify(inlines),
            _ => String::new(),
        };
    }
    let names = item
        .names("author")
        .or_else(|| item.names("editor"))
        .unwrap_or_default();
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
    label
}
