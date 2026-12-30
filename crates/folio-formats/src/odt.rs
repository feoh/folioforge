//! Writer for packaged OpenDocument Text documents.
use crate::{
    opendocument::parts::{self, MIMETYPE},
    package::write_deterministic_with_first_stored,
    registry::{ArtifactSink, FormatError, FormatOptions, OutputKind, Writer},
};
use folio_core::{model::Document, resource::ConversionContext};

#[derive(Clone, Copy, Debug, Default)]
pub struct OdtWriter;

impl Writer for OdtWriter {
    fn output_kind(&self) -> OutputKind {
        OutputKind::Binary
    }

    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        self.write_owned(document.clone(), options, context, sink)
    }

    fn write_owned(
        &self,
        document: Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        crate::highlight::validate_style(&options.syntax_highlighting, "odt")?;
        let error = |message: String| FormatError::new("odt", message);
        let members = parts::build(document, options, context, false)
            .map_err(|failure| FormatError {
                engine_status: failure.engine_status,
                ..error(failure.to_string())
            })?
            .into_members();
        let bytes =
            write_deterministic_with_first_stored("mimetype", MIMETYPE.as_bytes(), &members)
                .map_err(|failure| error(failure.to_string()))?;
        sink.write_main(&bytes)
            .map_err(|failure| error(failure.to_string()))
    }
}
