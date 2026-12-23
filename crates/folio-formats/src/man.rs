//! A native writer for the man output format.

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::roff::writer::{Dialect, Roff};
use folio_core::model::Document;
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
