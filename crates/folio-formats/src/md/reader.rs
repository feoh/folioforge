use crate::markdown::{MarkdownOptions, parse};
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::Document;
use folio_core::resource::ConversionContext;

/// A profile-aware adapter for one Pandoc Markdown input format.
#[derive(Clone, Copy, Debug)]
pub struct MarkdownReader {
    format: &'static str,
}

impl MarkdownReader {
    pub const fn new(format: &'static str) -> Self {
        Self { format }
    }

    pub const fn format(&self) -> &'static str {
        self.format
    }
}

impl Reader for MarkdownReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let source = std::str::from_utf8(source).map_err(|error| {
            FormatError::new(self.format, format!("input is not valid UTF-8: {error}"))
        })?;
        let markdown_options = MarkdownOptions::for_format(self.format)
            .and_then(|markdown_options| markdown_options.apply_overrides(&options.extensions))
            .map_err(|error| FormatError::new(self.format, error.to_string()))?;
        let parsed = parse(source, &markdown_options)
            .map_err(|error| FormatError::new(self.format, error.to_string()))?;
        let mut document = parsed.document;
        super::media::resolve_embedded_images(&mut document, context, self.format)?;
        Ok(document)
    }

    fn supports_extension(&self, name: &str) -> bool {
        MarkdownOptions::for_format(self.format)
            .is_ok_and(|options| options.supports_extension(name))
    }
}
