//! OpenDocument Text: `odt` packages, flat `fodt` XML and bare `opendocument`
//! content. The readers and writers share one mapping of text content.
//!
//! Page layout, drawings other than images and tracked changes are not modeled.
mod content;
mod highlight_styles;
mod metadata;
pub(crate) mod parts;
mod reader;
mod standalone;
mod styles;
mod xml;

pub(crate) use highlight_styles::{
    TOKENS as HIGHLIGHT_TOKENS, token_colors as highlight_token_colors,
};
pub(crate) use metadata::utc_timestamp;
pub use reader::OpenDocumentReader;

use crate::{
    layout::{blocks::wrap_columns, cat, cr},
    registry::{ArtifactSink, FormatError, FormatOptions, Writer},
};
use content::{ContentWriter, LinkedObjects};
use folio_core::{model::Document, resource::ConversionContext};

fn fail(message: impl Into<String>) -> FormatError {
    FormatError::new("opendocument", message)
}

/// Writes text content, alone or as a complete content document.
#[derive(Clone, Copy, Debug, Default)]
pub struct OpenDocumentWriter;

impl Writer for OpenDocumentWriter {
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
        let mut objects = LinkedObjects::default();
        let output = {
            let mut writer = ContentWriter::new(options, &mut objects);
            standalone::set_locale(&mut writer, &document.metadata);
            writer.find_link_targets(&document.blocks);
            if crate::template::is_wanted(options) {
                standalone::content_document(
                    &mut writer,
                    document.blocks,
                    &document.metadata,
                    options,
                )?
            } else {
                standalone::summary(&mut writer, &document.metadata)?;
                let body = writer.blocks(&document.blocks)?;
                drop(document);
                if body.is_empty() {
                    "\n".to_owned()
                } else {
                    cat![body, cr()].render(wrap_columns(options))
                }
            }
        };
        for (code, warning, cause) in objects.warnings {
            context.warn(code, warning, cause);
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| fail(format!("write opendocument: {error}")))
    }
}

/// Writes a whole text document as one XML file.
#[derive(Clone, Copy, Debug, Default)]
pub struct FodtWriter;

impl Writer for FodtWriter {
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
        crate::highlight::validate_style(&options.syntax_highlighting, "fodt")?;
        let mut output = parts::build(document, options, context, true)?.flatten()?;
        if !crate::template::is_wanted(options) {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| fail(format!("write fodt: {error}")))
    }
}
