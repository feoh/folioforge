//! CSL items taken from a document's `references` metadata, whatever mix of
//! strings, inlines and maps they are written in there.

use super::date::{CslDate, edtf};
use super::markup::push_inline;
use super::rich_text;
use folio_core::model::{Attr, Block, Document, Inline, MetaValue};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const DATES: [&str; 6] = [
    "accessed",
    "container",
    "event-date",
    "issued",
    "original-date",
    "submitted",
];
const NAMES: [&str; 13] = [
    "author",
    "collection-editor",
    "composer",
    "container-author",
    "director",
    "editor",
    "editorial-director",
    "illustrator",
    "interviewer",
    "original-author",
    "recipient",
    "reviewed-author",
    "translator",
];

#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) variables: BTreeMap<String, Variable>,
}

#[derive(Clone, Debug)]
pub(crate) enum Variable {
    /// Text without markup.
    Text(String),
    Rich(Vec<Inline>),
    Names(Vec<Name>),
    Date(Date),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Name {
    pub(crate) family: Option<String>,
    pub(crate) given: Option<String>,
    pub(crate) dropping_particle: Option<String>,
    pub(crate) non_dropping_particle: Option<String>,
    pub(crate) suffix: Option<String>,
    pub(crate) literal: Option<String>,
    pub(crate) comma_suffix: bool,
    static_ordering: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Date {
    pub(crate) parts: Vec<Vec<i64>>,
    pub(crate) circa: bool,
    pub(crate) season: Option<i64>,
    pub(crate) literal: Option<String>,
}

/// The items of the document's bibliography that have an id.
pub(crate) fn items(document: &Document) -> Vec<Item> {
    placed_items(document)
        .into_iter()
        .map(|(_, item)| item)
        .collect()
}

/// [`items`], each with its place in the list.
pub(super) fn placed_items(document: &Document) -> Vec<(usize, Item)> {
    match document.metadata.get("references") {
        Some(MetaValue::List(references)) => references
            .iter()
            .enumerate()
            .filter_map(|(place, reference)| Some((place, Item::read(reference)?)))
            .collect(),
        _ => Vec::new(),
    }
}

impl Item {
    /// The language that the item gives.
    pub(super) fn language(&self) -> Option<String> {
        match self.variables.get("language")? {
            Variable::Text(language) => Some(language.clone()),
            Variable::Rich(inlines) => Some(crate::layout::blocks::stringify(inlines)),
            Variable::Names(_) | Variable::Date(_) => None,
        }
    }

    fn read(reference: &MetaValue) -> Option<Self> {
        let MetaValue::Map(fields) = reference else {
            return None;
        };
        let mut item = Self {
            id: String::new(),
            kind: String::new(),
            variables: BTreeMap::new(),
        };
        let mut has_id = false;
        for (key, value) in fields {
            let name = variable_name(key);
            match name.as_str() {
                "id" => {
                    item.id = plain(value);
                    has_id = true;
                }
                "type" => item.kind = plain(value),
                _ => {
                    let variable = Variable::read(&name, value);
                    item.variables.insert(name, variable);
                }
            }
        }
        has_id.then_some(item)
    }

    /// The item with its id and type as variables that a style can show. The
    /// key takes the place of any other citation key.
    pub(super) fn with_own_variables(mut self) -> Self {
        for (name, value) in [
            ("id", &self.id),
            ("citation-key", &self.id),
            ("type", &self.kind),
        ] {
            let value = Variable::Text(value.clone());
            self.variables.insert(name.to_owned(), value);
        }
        self
    }

    pub(crate) fn names(&self, name: &str) -> Option<&[Name]> {
        match self.variables.get(name) {
            Some(Variable::Names(names)) => Some(names),
            _ => None,
        }
    }

    /// The lists of names, in the order of the names of their variables.
    pub(super) fn all_names(&self) -> impl Iterator<Item = &[Name]> {
        self.variables
            .values()
            .filter_map(|variable| match variable {
                Variable::Names(names) if !names.is_empty() => Some(names.as_slice()),
                _ => None,
            })
    }

    pub(crate) fn date(&self, name: &str) -> Option<&Date> {
        match self.variables.get(name) {
            Some(Variable::Date(date)) => Some(date),
            _ => None,
        }
    }

    pub(super) fn to_json(&self) -> Value {
        let mut members = Map::new();
        for (name, variable) in &self.variables {
            members.insert(name.clone(), variable.to_json());
        }
        members.insert("id".into(), self.id.clone().into());
        members.insert("type".into(), self.kind.clone().into());
        // Members are written in the order of their names.
        let mut members = members.into_iter().collect::<Vec<_>>();
        members.sort_by(|left, right| left.0.cmp(&right.0));
        Value::Object(members.into_iter().collect())
    }
}

/// Variable names are lowercase except for the identifiers CSL writes in
/// capitals.
fn variable_name(key: &str) -> String {
    let lowercase = key.to_lowercase();
    match lowercase.as_str() {
        "doi" | "isbn" | "issn" | "pmcid" | "pmid" | "url" => key.to_uppercase(),
        _ => lowercase,
    }
}

impl Variable {
    fn read(name: &str, value: &MetaValue) -> Self {
        if DATES.contains(&name) {
            return Self::Date(Date::read(value));
        }
        if NAMES.contains(&name) {
            return Self::Names(match value {
                MetaValue::List(names) => names.iter().filter_map(Name::read).collect(),
                other => Name::read(other).into_iter().collect(),
            });
        }
        match value {
            MetaValue::Inlines(inlines) => Self::Rich(inlines.clone()),
            MetaValue::Blocks(blocks) => Self::Rich(flatten(blocks)),
            other => Self::Text(plain(other)),
        }
    }

    fn to_json(&self) -> Value {
        match self {
            Self::Text(text) => text.clone().into(),
            Self::Rich(inlines) => rich_text::render(inlines).into(),
            Self::Names(names) => names.iter().map(Name::to_json).collect(),
            Self::Date(date) => date.to_json(),
        }
    }
}

impl Name {
    fn read(value: &MetaValue) -> Option<Self> {
        let fields = match value {
            MetaValue::Map(fields) => fields,
            MetaValue::String(_) | MetaValue::Inlines(_) | MetaValue::Blocks(_) => {
                return Some(Self {
                    literal: Some(plain(value)),
                    ..Self::default()
                });
            }
            MetaValue::Bool(_) | MetaValue::List(_) => return None,
        };
        let text = |key: &str| fields.get(key).map(plain);
        let flag = |key: &str| fields.get(key).is_some_and(is_true);
        Some(Self {
            family: text("family"),
            given: text("given"),
            dropping_particle: text("dropping-particle"),
            non_dropping_particle: text("non-dropping-particle"),
            suffix: text("suffix"),
            literal: text("literal"),
            comma_suffix: flag("comma-suffix"),
            static_ordering: flag("static-ordering"),
        })
    }

    /// Whether a part is there but has no text.
    pub(super) fn has_empty_part(&self) -> bool {
        [
            &self.family,
            &self.given,
            &self.dropping_particle,
            &self.non_dropping_particle,
            &self.suffix,
        ]
        .into_iter()
        .any(|part| part.as_deref() == Some(""))
    }

    fn to_json(&self) -> Value {
        let mut members = Map::new();
        if self.comma_suffix {
            members.insert("comma-suffix".into(), true.into());
        }
        for (name, value) in [
            ("dropping-particle", &self.dropping_particle),
            ("family", &self.family),
            ("given", &self.given),
            ("literal", &self.literal),
            ("non-dropping-particle", &self.non_dropping_particle),
        ] {
            if let Some(value) = value {
                members.insert(name.into(), value.clone().into());
            }
        }
        if self.static_ordering {
            members.insert("static-ordering".into(), true.into());
        }
        if let Some(suffix) = &self.suffix {
            members.insert("suffix".into(), suffix.clone().into());
        }
        Value::Object(members)
    }
}

impl Date {
    fn read(value: &MetaValue) -> Self {
        let fields = match value {
            MetaValue::Map(fields) => fields,
            MetaValue::List(ranges) => {
                let parts = ranges
                    .iter()
                    .filter_map(|range| match range {
                        MetaValue::Map(fields) => year_month_day(fields),
                        _ => None,
                    })
                    .collect();
                return Self {
                    parts,
                    ..Self::default()
                };
            }
            other => {
                return edtf(&plain(other)).unwrap_or_default().into();
            }
        };
        if let Some(raw) = fields.get("raw") {
            return edtf(&plain(raw)).unwrap_or_default().into();
        }
        let season = number(fields, "season");
        let parts = match fields.get("date-parts") {
            Some(MetaValue::List(ranges)) => ranges
                .iter()
                .filter_map(|range| match range {
                    MetaValue::List(parts) => Some(
                        parts
                            .iter()
                            .map(|part| plain(part).trim().parse().unwrap_or(0))
                            .collect(),
                    ),
                    _ => None,
                })
                .collect(),
            _ => year_month_day(fields)
                .map(|mut parts| {
                    if parts.len() == 1 {
                        parts.extend(season.map(|season| season + 20));
                    }
                    parts
                })
                .into_iter()
                .collect(),
        };
        Self {
            parts,
            circa: fields.get("circa").is_some_and(is_true),
            season,
            literal: fields.get("literal").map(plain),
        }
    }

    fn to_json(&self) -> Value {
        let mut members = Map::new();
        if self.circa {
            members.insert("circa".into(), true.into());
        }
        let parts = self
            .parts
            .iter()
            .map(|parts| match parts.as_slice() {
                [] => json!([0]),
                parts => json!(parts),
            })
            .collect::<Vec<_>>();
        members.insert("date-parts".into(), parts.into());
        if let Some(literal) = &self.literal {
            members.insert("literal".into(), literal.clone().into());
        }
        if let Some(season) = self.season {
            members.insert("season".into(), season.into());
        }
        Value::Object(members)
    }
}

impl From<CslDate> for Date {
    fn from(date: CslDate) -> Self {
        // The open end of a range is a part of its own.
        let open = |parts: Vec<i64>| if parts.is_empty() { vec![0] } else { parts };
        let is_range = date.parts.len() > 1;
        Self {
            parts: if is_range {
                date.parts.into_iter().map(open).collect()
            } else {
                date.parts
            },
            circa: date.circa,
            season: None,
            literal: None,
        }
    }
}

fn number(fields: &BTreeMap<String, MetaValue>, key: &str) -> Option<i64> {
    plain(fields.get(key)?).trim().parse().ok()
}

fn year_month_day(fields: &BTreeMap<String, MetaValue>) -> Option<Vec<i64>> {
    let mut parts = vec![number(fields, "year")?];
    if let Some(month) = number(fields, "month") {
        parts.push(month);
        parts.extend(number(fields, "day"));
    }
    Some(parts)
}

fn is_true(value: &MetaValue) -> bool {
    match value {
        MetaValue::Bool(value) => *value,
        other => plain(other) == "true",
    }
}

fn plain(value: &MetaValue) -> String {
    match value {
        MetaValue::String(text) => text.clone(),
        MetaValue::Bool(value) => value.to_string(),
        MetaValue::Inlines(inlines) => crate::layout::blocks::stringify(inlines),
        MetaValue::Blocks(blocks) => crate::layout::blocks::stringify(&flatten(blocks)),
        MetaValue::Map(_) | MetaValue::List(_) => String::new(),
    }
}

/// Blocks as one run of inlines, with line breaks between them.
fn flatten(blocks: &[Block]) -> Vec<Inline> {
    let mut joined = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            joined.push(Inline::LineBreak);
        }
        let inlines = match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                inlines.clone()
            }
            Block::LineBlock(lines) => lines.join(&Inline::LineBreak),
            Block::CodeBlock(_, code) => vec![Inline::Code(Attr::empty(), code.clone())],
            Block::RawBlock(format, text) => vec![Inline::RawInline(format.clone(), text.clone())],
            Block::BlockQuote(inner) | Block::Div(_, inner) | Block::Figure(_, _, inner) => {
                flatten(inner)
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                items.iter().flat_map(|item| flatten(item)).collect()
            }
            Block::DefinitionList(items) => {
                let mut inlines = Vec::new();
                for (term, definitions) in items {
                    inlines.extend(term.iter().cloned());
                    inlines.extend([Inline::Str(":".into()), Inline::Space]);
                    inlines.extend(
                        definitions
                            .iter()
                            .flat_map(|definition| flatten(definition)),
                    );
                }
                inlines
            }
            Block::HorizontalRule | Block::Table(_) => Vec::new(),
        };
        for inline in inlines {
            push_inline(&mut joined, inline);
        }
    }
    joined
}
