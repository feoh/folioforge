//! A native writer for the man output format.

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::roff::writer::{Dialect, Roff};
use folio_core::model::{Block, Document, MetaValue};
use folio_core::resource::ConversionContext;

pub struct ManWriter;

impl Writer for ManWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut body = Roff::new(options, Dialect::Man).render(&document.blocks)?;
        body.truncate(body.trim_end_matches('\n').len());
        let document = &with_rendered_metadata(document, options)?;
        let mut output = options
            .template
            .render(document, &body, "man", options.standalone, roff_escape)
            .map_err(|error| FormatError::new("man", error.to_string()))?;
        if !options.standalone && !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("man", format!("failed writing output: {error}")))
    }
}

/// The template inserts document metadata as it stands, so turn it into roff.
fn with_rendered_metadata(
    document: &Document,
    options: &FormatOptions,
) -> Result<Document, FormatError> {
    fn render(value: &MetaValue, options: &FormatOptions) -> Result<MetaValue, FormatError> {
        let text = |blocks: &[Block]| -> Result<MetaValue, FormatError> {
            let options = FormatOptions {
                wrap: crate::writer::WrapMode::None,
                ..options.clone()
            };
            let text = Roff::new(&options, Dialect::Man).render(blocks)?;
            let text = text.trim_end_matches('\n');
            Ok(MetaValue::String(
                text.strip_prefix(".PP\n").unwrap_or(text).to_owned(),
            ))
        };
        Ok(match value {
            MetaValue::Inlines(inlines) => text(&[Block::Plain(inlines.clone())])?,
            MetaValue::Blocks(blocks) => text(blocks)?,
            MetaValue::String(value) => MetaValue::String(roff_escape(value)),
            MetaValue::List(values) => MetaValue::List(
                values
                    .iter()
                    .map(|value| render(value, options))
                    .collect::<Result<_, _>>()?,
            ),
            MetaValue::Map(values) => MetaValue::Map(
                values
                    .iter()
                    .map(|(key, value)| Ok((key.clone(), render(value, options)?)))
                    .collect::<Result<_, FormatError>>()?,
            ),
            MetaValue::Bool(value) => MetaValue::Bool(*value),
        })
    }
    let mut document = document.clone();
    for value in document.metadata.values_mut() {
        *value = render(value, options)?;
    }
    Ok(document)
}

/// Escape metadata for the man template.
pub(crate) fn roff_escape(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for (index, ch) in text.chars().enumerate() {
        match ch {
            '\\' => result.push_str("\\e"),
            '-' => result.push_str("\\-"),
            '\n' => result.push_str("\n\\&"),
            '.' | '\'' if index == 0 => {
                result.push_str("\\&");
                result.push(ch);
            }
            _ => result.push(ch),
        }
    }
    result
}
