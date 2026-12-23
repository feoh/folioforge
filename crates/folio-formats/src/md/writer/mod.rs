//! One writer for Pandoc's Markdown, CommonMark and Markua output formats.
//! Extension switches decide the syntax; the variant covers what remains.
mod blocks;
mod escape;
mod html;
mod inlines;
mod metadata;
mod tables;

use crate::layout::{Doc, cat};
use crate::markdown::MarkdownOptions;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::tiki::identifiers::{IdentifierOptions, IdentifierRegistry};
use folio_core::model::{Block, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;

const MAX_DEPTH: usize = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Variant {
    Markdown,
    CommonMark,
    Markua,
}

/// Writer for one named format of the family.
pub struct MarkdownWriter {
    format: &'static str,
    variant: Variant,
}

impl MarkdownWriter {
    pub fn new(name: &str) -> Option<Self> {
        let (format, variant) = match name {
            "markdown" => ("markdown", Variant::Markdown),
            "markdown_strict" => ("markdown_strict", Variant::Markdown),
            "markdown_mmd" => ("markdown_mmd", Variant::Markdown),
            "markdown_phpextra" => ("markdown_phpextra", Variant::Markdown),
            "markdown_github" => ("markdown_github", Variant::Markdown),
            "commonmark" => ("commonmark", Variant::CommonMark),
            "commonmark_x" => ("commonmark_x", Variant::CommonMark),
            "gfm" => ("gfm", Variant::CommonMark),
            "markua" => ("markua", Variant::Markua),
            _ => return None,
        };
        Some(Self { format, variant })
    }
}

impl Writer for MarkdownWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let error = |message: String| FormatError::new(self.format, message);
        let extensions = MarkdownOptions::for_writer_format(self.format)
            .and_then(|extensions| extensions.apply_overrides(&options.extensions))
            .map_err(|failure| error(failure.to_string()))?;
        if options.standalone
            && (options.template.template.is_some()
                || options.template.data_dir.is_some()
                || !options.template.variables.is_empty()
                || !options.template.before_body.is_empty()
                || !options.template.after_body.is_empty()
                || options.template.language.is_some())
        {
            return Err(error(
                "custom Markdown templates, variables, includes, and language are not implemented"
                    .into(),
            ));
        }
        let mut renderer = Renderer::new(self, options, extensions, context);
        // Notes in metadata are numbered first, even when it is not printed.
        for value in document.metadata.values() {
            renderer.metadata_notes(value)?;
        }
        // The bibliography at the end comes back from the citations.
        let blocks = match document.blocks.split_last() {
            Some((Block::Div(attr, _), before))
                if attr.identifier == "refs" && renderer.on("citations") =>
            {
                before
            }
            _ => &document.blocks,
        };
        let body = renderer.blocks(blocks)?;
        let notes = renderer.notes()?;
        let columns = crate::layout::blocks::wrap_columns(options);
        let mut output = String::new();
        if options.standalone {
            output = metadata::standalone(&renderer, document, &options.template.metadata)?;
        }
        output.push_str(
            cat![body.chomp(), notes]
                .nestle()
                .render(columns)
                .trim_end_matches('\n'),
        );
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|failure| error(format!("failed writing output: {failure}")))
    }
}

struct Renderer<'a> {
    format: &'static str,
    variant: Variant,
    options: &'a FormatOptions,
    extensions: MarkdownOptions,
    context: &'a mut ConversionContext,
    /// Whether `<` and `>` are escaped with a backslash.
    angle_brackets: bool,
    notes: Vec<Vec<Block>>,
    identifiers: IdentifierRegistry,
    depth: usize,
    in_list: bool,
}

impl<'a> Renderer<'a> {
    fn new(
        writer: &MarkdownWriter,
        options: &'a FormatOptions,
        extensions: MarkdownOptions,
        context: &'a mut ConversionContext,
    ) -> Self {
        let angle_brackets = writer.variant == Variant::CommonMark
            || extensions.extension_enabled("all_symbols_escapable")
            || extensions.extension_enabled("angle_brackets_escapable");
        Self {
            format: writer.format,
            variant: writer.variant,
            options,
            extensions,
            context,
            angle_brackets,
            notes: Vec::new(),
            identifiers: IdentifierRegistry::default(),
            depth: 0,
            in_list: false,
        }
    }

    fn metadata_notes(&mut self, value: &MetaValue) -> Result<(), FormatError> {
        match value {
            MetaValue::Map(values) => values.values().try_for_each(|v| self.metadata_notes(v)),
            MetaValue::List(values) => values.iter().try_for_each(|v| self.metadata_notes(v)),
            MetaValue::Inlines(inlines) => self.inlines(inlines).map(drop),
            MetaValue::Blocks(blocks) => self.blocks(blocks).map(drop),
            MetaValue::Bool(_) | MetaValue::String(_) => Ok(()),
        }
    }

    fn on(&self, extension: &str) -> bool {
        self.extensions.extension_enabled(extension)
    }

    fn tab_stop(&self) -> usize {
        self.options.tab_stop.unwrap_or(4).clamp(1, 64)
    }

    /// A blank line would end an HTML block in CommonMark; write it as a
    /// character reference instead.
    fn html_block(&self, html: &str) -> Doc {
        crate::layout::text(&if self.variant == Variant::CommonMark {
            html.replace("\n\n", "\n&#10;")
        } else {
            html.to_owned()
        })
    }

    fn error(&self, message: String) -> FormatError {
        FormatError::new(self.format, message)
    }

    /// Whether a reader would give the heading this identifier by itself.
    fn automatic_identifier(&mut self, inlines: &[Inline], identifier: &str) -> bool {
        let automatic = self.identifiers.register(
            IdentifierOptions {
                auto: self.on("auto_identifiers") || self.on("gfm_auto_identifiers"),
                gfm: self.on("gfm_auto_identifiers"),
                ascii: self.on("ascii_identifiers"),
            },
            inlines,
        );
        automatic == identifier
    }

    fn markua_attr(&self, attr: &folio_core::model::Attr) -> Doc {
        crate::layout::text(&escape::markua_attributes(attr))
    }
}
