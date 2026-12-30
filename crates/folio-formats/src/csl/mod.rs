//! CSL JSON bibliography reader and writer.
//!
//! Pandoc stores CSL items under the document's `references` metadata field.
//! The writer converts those typed metadata values directly to CSL JSON; it
//! does not render citations or inspect the document body. The reader lives in
//! [`reader`].

mod abbreviations;
mod budget;
pub mod citeproc;
mod collation;
pub(crate) mod date;
mod disambiguate;
mod evaluate;
mod initials;
pub(crate) mod item;
mod json;
mod label;
mod locale;
mod locator;
mod markup;
mod number;
mod output;
mod processor;
mod reader;
mod render_date;
mod render_names;
mod rich_text;
mod sort;
mod style;
mod text_case;
mod word_field;

pub use abbreviations::Abbreviations;
pub(crate) use date::flatten_literals;
pub(crate) use locator::{org_locator, page_locator};
pub(crate) use markup::{push_inline, text_inlines};
pub use reader::{CslJsonReader, read};
pub(crate) use word_field::{Reference, word_citation, word_field_citation};

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Citation, CitationMode, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;
use serde_json::Value;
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
        // The references go through the citation processor in Pandoc, which
        // stops without a locale.
        let language = document
            .metadata
            .get("lang")
            .and_then(crate::notices::language);
        if let Some((tag, primary)) = language
            && !locale::has_locale(&tag, &primary)
        {
            let mut error = FormatError::new("csljson", format!("CiteprocLocaleNotFound: {tag}"));
            error.engine_status = Some(24);
            return Err(error);
        }
        let references = references_json(document);
        let mut bytes = serde_json::to_vec_pretty(&Value::Array(references))
            .map_err(|error| FormatError::new("csljson", error.to_string()))?;
        bytes.push(b'\n');
        sink.write_main(&bytes)
            .map_err(|error| FormatError::new("csljson", format!("failed writing output: {error}")))
    }
}

pub(crate) fn references_json(document: &Document) -> Vec<Value> {
    item::items(document)
        .iter()
        .map(item::Item::to_json)
        .collect()
}
