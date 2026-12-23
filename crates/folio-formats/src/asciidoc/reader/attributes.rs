//! Attribute lists: `[style#id.role%option,positional,key="value"]`.

use folio_core::model::Attr;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Attributes {
    pub identifier: String,
    pub roles: Vec<String>,
    pub positional: Vec<String>,
    pub named: BTreeMap<String, String>,
}

impl Attributes {
    pub fn positional(&self, index: usize) -> &str {
        self.positional.get(index).map_or("", String::as_str)
    }

    pub fn style(&self) -> &str {
        self.positional(0)
    }

    pub fn has_formatting(&self) -> bool {
        !self.identifier.is_empty() || !self.roles.is_empty() || !self.named.is_empty()
    }

    /// Later lists win for single values and add to the repeatable ones.
    pub fn extend(&mut self, other: Self) {
        if !other.identifier.is_empty() {
            self.identifier = other.identifier;
        }
        self.roles.extend(other.roles);
        self.positional.extend(other.positional);
        for (key, value) in other.named {
            if key == "options" {
                self.add_options(&value);
            } else {
                self.named.insert(key, value);
            }
        }
    }

    pub fn add_options(&mut self, options: &str) {
        self.named
            .entry("options".to_owned())
            .and_modify(|present| {
                present.push(',');
                present.push_str(options);
            })
            .or_insert_with(|| options.to_owned());
    }

    pub fn has_option(&self, option: &str) -> bool {
        self.named
            .get("options")
            .is_some_and(|options| options.split(',').any(|present| present == option))
    }

    fn insert(&mut self, key: String, value: String) {
        match key.as_str() {
            "options" => self.add_options(&value),
            _ => {
                self.named.insert(key, value);
            }
        }
    }

    fn finish(mut self) -> Self {
        if let Some(identifier) = self.named.remove("id") {
            self.identifier = identifier;
        }
        if let Some(roles) = self.named.remove("role") {
            self.roles
                .extend(roles.split_whitespace().map(str::to_owned));
        }
        self
    }

    pub fn to_attr(&self) -> Attr {
        Attr {
            identifier: self.identifier.clone(),
            classes: self.roles.clone(),
            key_values: self
                .named
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        }
    }

    /// The attributes of a container added around content that cannot hold
    /// them itself.
    pub fn to_wrapper(&self) -> Attr {
        let mut attr = self.to_attr();
        attr.key_values
            .insert(0, ("wrapper".to_owned(), "1".to_owned()));
        attr
    }
}

/// Read an attribute list that starts at `[`. Returns the attributes and the
/// number of bytes read, including both brackets.
pub(super) fn attribute_list(source: &str) -> Option<(Attributes, usize)> {
    let mut rest = source.strip_prefix('[')?;
    let mut attributes = Attributes::default();
    if let Some(after) = rest.strip_prefix(']') {
        return Some((attributes, source.len() - after.len()));
    }
    let blank = rest.trim_start_matches(' ');
    if blank.starts_with(']') {
        return None;
    }
    let mut first = true;
    loop {
        if first && let Some(after) = shorthand(rest, &mut attributes) {
            rest = after;
        } else {
            if !first {
                rest = rest.trim_start_matches([' ', '\n']);
            }
            if let Some(quoted) = rest.strip_prefix('"') {
                let (value, after) = quoted.split_once('"')?;
                attributes.positional.push(value.to_owned());
                rest = after;
            } else if let Some((key, after)) = key(rest) {
                let after = after.trim_start_matches(' ');
                let (value, after) = match after.strip_prefix('"') {
                    Some(quoted) => quoted.split_once('"')?,
                    None => {
                        let (value, after) = unquoted(after)?;
                        (value.trim_end(), after)
                    }
                };
                attributes.insert(key.to_owned(), value.to_owned());
                rest = after;
            } else {
                let (value, after) = unquoted(rest)?;
                attributes.positional.push(value.trim_end().to_owned());
                rest = after;
            }
        }
        first = false;
        if let Some(after) = rest.strip_prefix(',') {
            rest = after;
        } else {
            let after = rest.strip_prefix(']')?;
            return Some((attributes.finish(), source.len() - after.len()));
        }
    }
}

fn unquoted(source: &str) -> Option<(&str, &str)> {
    let end = source.find([',', ']'])?;
    Some(source.split_at(end))
}

fn key(source: &str) -> Option<(&str, &str)> {
    let end = source.find(['=', ',', ']', '"'])?;
    let after = source[end..].strip_prefix('=')?;
    (end > 0).then_some((&source[..end], after))
}

/// The first entry may be `style#id.role%option`.
fn shorthand<'s>(source: &'s str, attributes: &mut Attributes) -> Option<&'s str> {
    const MARKS: [char; 3] = ['.', '#', '%'];
    let trimmed = source.trim_start_matches(' ');
    let end = trimmed
        .find(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '-' | '_')))
        .unwrap_or(trimmed.len());
    let marked = trimmed[end..].trim_start_matches(' ');
    if !marked.starts_with(MARKS) {
        return None;
    }
    let mut parsed = Attributes::default();
    if end > 0 {
        parsed.positional.push(trimmed[..end].to_owned());
    }
    let mut rest = marked;
    while let Some(mark) = rest.chars().next().filter(|mark| MARKS.contains(mark)) {
        rest = &rest[1..];
        let end = rest.find(['.', '#', '%', ',', ']'])?;
        let value = rest[..end].trim();
        match mark {
            '.' => parsed
                .roles
                .extend(value.split_whitespace().map(str::to_owned)),
            '#' => parsed.identifier = value.to_owned(),
            _ => parsed.add_options(value),
        }
        rest = &rest[end..];
    }
    *attributes = parsed;
    Some(rest)
}

/// The attributes before a formatted phrase: `[red]#text#`. Named attributes
/// mean nothing here, and plain words are roles.
pub(super) fn phrase_attributes(source: &str) -> Option<(Attributes, usize)> {
    let content = source.strip_prefix('[')?;
    let mut attributes = Attributes::default();
    if let Some(quoted) = content.strip_prefix('"') {
        let (roles, after) = quoted.split_once('"')?;
        attributes.roles = roles.split_whitespace().map(str::to_owned).collect();
        let end = after
            .find(']')
            .filter(|end| *end == 0 || after.starts_with(','))?;
        return Some((attributes, source.len() - after.len() + end + 1));
    }
    let end = content.find(']')?;
    let content = &content[..end];
    let first = content.split(',').next().unwrap_or_default().trim();
    if first.starts_with(['.', '#', '%']) {
        let closed = format!("{first}]");
        shorthand(&closed, &mut attributes)?;
        attributes.positional.clear();
    } else {
        attributes.roles = first.split_whitespace().map(str::to_owned).collect();
    }
    Some((attributes, end + 2))
}

/// The bracketed text after a web address: a label, optionally followed by
/// named attributes. A list of any other shape is not part of the link.
pub(super) fn link_label(source: &str) -> Option<(String, Attributes, usize)> {
    let content = source.strip_prefix('[')?;
    if content
        .strip_prefix('"')
        .is_some_and(|quoted| quoted.contains('"'))
    {
        let (mut attributes, length) = attribute_list(source)?;
        if attributes.positional.len() != 1 {
            return None;
        }
        return Some((attributes.positional.remove(0), attributes, length));
    }
    let end = content.find(']')?;
    if !content[..end].contains('=') {
        return Some((content[..end].to_owned(), Attributes::default(), end + 2));
    }
    let equals = content.find('=')?;
    let comma = content[..equals].rfind(',')?;
    let label = &content[..comma];
    if label.is_empty() || label.contains('"') {
        return None;
    }
    let named = format!("[{}", content[comma + 1..].trim_start());
    let skipped = content.len() + 1 - named.len();
    let (attributes, length) = attribute_list(&named)?;
    if !attributes.positional.is_empty() {
        return None;
    }
    Some((label.to_owned(), attributes, skipped + length))
}
