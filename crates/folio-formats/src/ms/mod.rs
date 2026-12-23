//! A native, partial writer for the groff ms macro package.
//!
//! It emits fragment requests directly from the typed document tree. Pandoc is
//! used only by the conformance tests; no roff or PDF program is invoked here.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::roff::writer::{Dialect, Roff};
use crate::template;
use folio_core::model::Document;
use folio_core::resource::ConversionContext;

pub struct MsWriter;

impl Writer for MsWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut writer = Roff::new(options, Dialect::Ms);
        let variables = template::begin(document, options, &mut writer)?;
        let body = writer.render(&document.blocks)?;
        let output = template::finish_text("ms", options, variables, &body)?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("ms", format!("failed writing output: {error}")))
    }
}
