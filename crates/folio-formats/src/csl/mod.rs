//! CSL JSON bibliography reader and writer.
//!
//! Pandoc stores CSL items under the document's `references` metadata field.
//! The writer converts those typed metadata values directly to CSL JSON; it
//! does not render citations or inspect the document body. The reader lives in
//! [`reader`].

pub mod citeproc;
pub(crate) mod date;
mod json;
mod markup;
mod reader;

pub(crate) use markup::text_inlines;
pub use reader::{CslJsonReader, read};

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Citation, CitationMode, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;
use serde_json::{Map, Number, Value};
use std::collections::BTreeMap;

/// A document that holds a bibliography and cites all of it.
pub(crate) fn references_document(references: Vec<BTreeMap<String, MetaValue>>) -> Document {
    let mut document = Document::empty();
    document.api_version = vec![1, 23, 1, 2];
    let citation = Citation {
        id: "*".into(),
        mode: CitationMode::NormalCitation,
        prefix: Vec::new(),
        suffix: Vec::new(),
        note_number: 0,
        hash: 0,
    };
    let text = vec![Inline::Str("[@*]".into())];
    document.metadata.insert(
        "nocite".into(),
        MetaValue::Inlines(vec![Inline::Cite(vec![citation], text)]),
    );
    let references = references.into_iter().map(MetaValue::Map).collect();
    document
        .metadata
        .insert("references".into(), MetaValue::List(references));
    document
}

/// Append `a`, `b`, ... to the second and later items that share an id. After
/// `z` the suffixes go on through the following code points.
pub(crate) fn disambiguate_ids(references: &mut [BTreeMap<String, MetaValue>]) {
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for reference in references {
        let Some(MetaValue::String(id)) = reference.get_mut("id") else {
            continue;
        };
        let count = seen.entry(id.clone()).or_default();
        if *count > 0 {
            id.extend(char::from_u32(u32::from('a') + *count - 1));
        }
        *count += 1;
    }
}

pub struct CslJsonWriter;

impl Writer for CslJsonWriter {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let references = references_json(document);
        let mut bytes = serde_json::to_vec_pretty(&Value::Array(references))
            .map_err(|error| FormatError::new("csljson", error.to_string()))?;
        bytes.push(b'\n');
        sink.write_main(&bytes)
            .map_err(|error| FormatError::new("csljson", format!("failed writing output: {error}")))
    }
}

pub(crate) fn references_json(document: &Document) -> Vec<Value> {
    match document.metadata.get("references") {
        Some(MetaValue::List(references)) => references
            .iter()
            .filter_map(|reference| match reference {
                MetaValue::Map(fields) => Some(meta_map(fields, false)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn meta_map(values: &BTreeMap<String, MetaValue>, date_parts: bool) -> Value {
    let mut output = Map::new();
    for (key, value) in values {
        output.insert(
            key.clone(),
            meta_value(value, date_parts || key == "date-parts"),
        );
    }
    Value::Object(output)
}

fn meta_value(value: &MetaValue, date_parts: bool) -> Value {
    match value {
        MetaValue::Map(values) => meta_map(values, date_parts),
        MetaValue::List(values) => Value::Array(
            values
                .iter()
                .map(|value| meta_value(value, date_parts))
                .collect(),
        ),
        MetaValue::Bool(value) => Value::Bool(*value),
        MetaValue::String(value) => text_value(value, date_parts),
        MetaValue::Inlines(values) => text_value(&inline_text(values), date_parts),
        MetaValue::Blocks(values) => Value::String(block_text(values)),
    }
}

fn text_value(value: &str, date_parts: bool) -> Value {
    if date_parts {
        if let Ok(number) = value.parse::<i64>() {
            return Value::Number(Number::from(number));
        }
    }
    Value::String(value.to_owned())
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

fn block_text(blocks: &[Block]) -> String {
    let mut paragraphs = Vec::new();
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                paragraphs.push(inline_text(inlines));
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                let text = block_text(children);
                if !text.is_empty() {
                    paragraphs.push(text);
                }
            }
            _ => {}
        }
    }
    paragraphs.join("\n")
}
