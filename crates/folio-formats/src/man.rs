//! A native writer for the man output format.

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::roff::writer::{Dialect, Roff};
use crate::template;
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
        let mut writer = Roff::new(options, Dialect::Man);
        let variables = template::begin(document, options, &mut writer)?;
        let body = writer.render(&document.blocks)?;
        let output = template::finish_text("man", options, variables, &body)?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("man", format!("failed writing output: {error}")))
    }
}
