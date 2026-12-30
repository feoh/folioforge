//! Values that templates are filled in with.

use crate::layout::{self, Doc, Node};
use crate::registry::FormatError;
use folio_core::model::{Block, Inline, MetaValue};
use std::collections::BTreeMap;

const MAX_VALUE_DEPTH: usize = 128;

#[derive(Clone, Debug, PartialEq)]
pub enum TemplateValue {
    Null,
    Bool(bool),
    Text(Doc),
    List(Vec<Self>),
    Map(BTreeMap<String, Self>),
}

impl From<&str> for TemplateValue {
    fn from(source: &str) -> Self {
        Self::Text(layout::text(source))
    }
}
impl From<String> for TemplateValue {
    fn from(source: String) -> Self {
        source.as_str().into()
    }
}
impl From<Doc> for TemplateValue {
    fn from(doc: Doc) -> Self {
        Self::Text(doc)
    }
}
impl From<bool> for TemplateValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}
impl<T: Into<TemplateValue>> From<Vec<T>> for TemplateValue {
    fn from(values: Vec<T>) -> Self {
        Self::List(values.into_iter().map(Into::into).collect())
    }
}

impl TemplateValue {
    /// Edit every text in the value.
    pub(super) fn map_text(self, edit: &dyn Fn(Doc) -> Doc) -> Self {
        match self {
            Self::Text(doc) => Self::Text(edit(doc)),
            Self::List(values) => {
                let values = values.into_iter();
                Self::List(values.map(|value| value.map_text(edit)).collect())
            }
            Self::Map(fields) => {
                let fields = fields.into_iter();
                Self::Map(fields.map(|(k, value)| (k, value.map_text(edit))).collect())
            }
            value => value,
        }
    }

    pub(super) fn is_truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(value) => *value,
            Self::Text(doc) => !doc.is_empty(),
            Self::List(values) => values.iter().any(Self::is_truthy),
            Self::Map(_) => true,
        }
    }

    pub(super) fn lookup(&self, path: &[String]) -> Option<&Self> {
        path.iter().try_fold(self, |value, part| match value {
            Self::Map(fields) => fields.get(part),
            _ => None,
        })
    }

    fn to_json(&self) -> serde_json::Value {
        match self {
            Self::Null => serde_json::Value::Null,
            Self::Bool(value) => (*value).into(),
            Self::Text(doc) => doc.plain_text().into(),
            Self::List(values) => values.iter().map(Self::to_json).collect(),
            Self::Map(fields) => fields
                .iter()
                .map(|(name, value)| (name.clone(), value.to_json()))
                .collect(),
        }
    }
}

/// Renders pieces of a document's metadata in the markup of a writer.
pub trait FragmentWriter {
    /// Whether a space before markup that is left out stays at the end of a
    /// metadata field.
    fn keeps_last_space(&self) -> bool {
        false
    }
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError>;
    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError>;
}

/// The variables of a template.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TemplateContext(BTreeMap<String, TemplateValue>);

impl TemplateContext {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set a variable, replacing one that the document or the user set.
    pub fn insert(&mut self, name: impl Into<String>, value: impl Into<TemplateValue>) {
        self.0.insert(name.into(), value.into());
    }

    /// Set a variable unless the document or the user already did.
    pub fn define(&mut self, name: &str, value: impl Into<TemplateValue>) {
        if !self.0.contains_key(name) {
            self.insert(name, value);
        }
    }

    /// Add a value after those a variable already has.
    pub fn append(&mut self, name: &str, value: impl Into<TemplateValue>) {
        match self.0.remove(name) {
            None => self.insert(name, value),
            Some(existing) => {
                self.insert(name, existing);
                self.extend(name, vec![value.into()]);
            }
        }
    }

    /// Make a variable a list and add values to it.
    pub fn extend<T: Into<TemplateValue>>(&mut self, name: &str, values: Vec<T>) {
        let mut list = match self.0.remove(name) {
            None => Vec::new(),
            Some(TemplateValue::List(values)) => values,
            Some(value) => vec![value],
        };
        list.extend(values.into_iter().map(Into::into));
        self.insert(name, TemplateValue::List(list));
    }

    /// Add the values of another context after those the variables have.
    pub fn merge(&mut self, other: Self) {
        for (name, value) in other.0 {
            match value {
                TemplateValue::List(values) if self.0.contains_key(&name) => {
                    self.extend(&name, values);
                }
                value => self.append(&name, value),
            }
        }
    }

    /// Take over all variables of another context.
    pub fn replace(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    /// Edit every text of the variables.
    pub(super) fn map_text(self, edit: &dyn Fn(Doc) -> Doc) -> Self {
        let fields = self.0.into_iter();
        Self(fields.map(|(k, value)| (k, value.map_text(edit))).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn remove(&mut self, name: &str) -> Option<TemplateValue> {
        self.0.remove(name)
    }

    pub fn value(&self, name: &str) -> Option<&TemplateValue> {
        self.0.get(name)
    }

    pub fn fields(&self) -> &BTreeMap<String, TemplateValue> {
        &self.0
    }

    /// A variable that is a single text.
    pub fn text(&self, name: &str) -> Option<Doc> {
        match self.value(name) {
            Some(TemplateValue::Text(doc)) => Some(doc.clone()),
            _ => None,
        }
    }

    /// A variable that is a text or a list of nothing but texts.
    pub fn texts(&self, name: &str) -> Vec<Doc> {
        match self.value(name) {
            Some(TemplateValue::Text(doc)) => vec![doc.clone()],
            Some(TemplateValue::List(values)) => values
                .iter()
                .map(|value| match value {
                    TemplateValue::Text(doc) => Some(doc.clone()),
                    _ => None,
                })
                .collect::<Option<_>>()
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    pub fn is_set(&self, name: &str) -> bool {
        self.value(name).is_some_and(TemplateValue::is_truthy)
    }

    pub(super) fn json(&self) -> String {
        TemplateValue::Map(self.0.clone()).to_json().to_string()
    }

    pub(super) fn into_value(self) -> TemplateValue {
        TemplateValue::Map(self.0)
    }

    /// Metadata in the markup of the writer.
    pub fn from_metadata(
        metadata: &BTreeMap<String, MetaValue>,
        writer: &mut dyn FragmentWriter,
    ) -> Result<Self, FormatError> {
        let mut context = Self::new();
        for (name, value) in metadata {
            context.insert(name.clone(), metadata_value(value, writer, 0)?);
        }
        Ok(context)
    }
}

/// Markup that a writer leaves out can have a space before it. The text can end
/// with line feeds, which start no new line in the template either.
fn without_last_space(mut text: Doc) -> Doc {
    while matches!(
        text.nodes().last(),
        Some(Node::Space | Node::NewLine | Node::Cr)
    ) {
        text.nodes_mut().pop();
    }
    text
}

fn line(inlines: &[Inline], writer: &mut dyn FragmentWriter) -> Result<Doc, FormatError> {
    let text = writer.inlines(inlines)?;
    Ok(match writer.keeps_last_space() {
        true => text,
        false => without_last_space(text),
    })
}

fn metadata_value(
    value: &MetaValue,
    writer: &mut dyn FragmentWriter,
    depth: usize,
) -> Result<TemplateValue, FormatError> {
    if depth > MAX_VALUE_DEPTH {
        return Err(FormatError::new(
            "template",
            "metadata is nested too deeply",
        ));
    }
    Ok(match value {
        MetaValue::Map(fields) => TemplateValue::Map(
            fields
                .iter()
                .map(|(name, value)| Ok((name.clone(), metadata_value(value, writer, depth + 1)?)))
                .collect::<Result<_, FormatError>>()?,
        ),
        MetaValue::List(values) => TemplateValue::List(
            values
                .iter()
                .map(|value| metadata_value(value, writer, depth + 1))
                .collect::<Result<_, _>>()?,
        ),
        MetaValue::Bool(value) => TemplateValue::Bool(*value),
        MetaValue::String(source) => line(&words(source), writer)?.into(),
        MetaValue::Inlines(inlines) => line(inlines, writer)?.into(),
        MetaValue::Blocks(blocks) => writer.blocks(blocks)?.into(),
    })
}

/// Plain text as inlines, with its spaces and line breaks set apart.
pub fn words(source: &str) -> Vec<Inline> {
    let is_space = |ch: char| matches!(ch, ' ' | '\t' | '\r' | '\n');
    let mut inlines = Vec::new();
    let mut rest = source;
    while !rest.is_empty() {
        let end = rest.find(is_space).unwrap_or(rest.len());
        if end > 0 {
            inlines.push(Inline::Str(rest[..end].to_owned()));
        }
        rest = &rest[end..];
        let end = rest.find(|ch| !is_space(ch)).unwrap_or(rest.len());
        if end > 0 {
            inlines.push(match rest[..end].contains(['\r', '\n']) {
                true => Inline::SoftBreak,
                false => Inline::Space,
            });
        }
        rest = &rest[end..];
    }
    inlines
}
