//! HTML 4/5 writers and the HTML5-tree-based reader.

mod attributes;
pub(crate) mod book;
mod code;
pub(crate) mod contents;
mod email;
pub(crate) mod flow;
pub(crate) mod markup;
mod math_output;
pub(crate) mod page;
mod reader;
pub(crate) mod render;
mod self_contained;
mod table;
mod tags;
pub(crate) mod terms;

use crate::registry::{
    ArtifactSink, FormatError, FormatOptions, MathMethod, SyntaxHighlighting, Writer,
};
use crate::slides::SlideFormat;
use crate::template;
use crate::writer::WrapMode;
pub(crate) use attributes::{RepeatedAttributes, is_html5_attribute, output_identifier};
pub(crate) use contents::without_links_and_notes;
use flow::{FlowBuilder, Source};
use folio_core::model::{Attr, Document, MathType};
use folio_core::resource::ConversionContext;
use markup::Markup;
pub use reader::HtmlReader;
use render::Renderer;
pub(crate) use render::{is_equation_reference, is_math_environment};
pub use self_contained::embed_resources;
pub(crate) use tags::decode_text;

pub(crate) fn is_docbook_block_element(name: &str) -> bool {
    tags::is_docbook_block_element(name)
}

/// Warn about the formulas that stay TeX, also those of the metadata if the
/// output has a template.
pub(crate) fn warn_about_math(
    document: &Document,
    has_template: bool,
    options: &FormatOptions,
    context: &mut ConversionContext,
) {
    let convert: fn(&str, MathType) -> Result<(), String> = match options.math_method {
        None | Some(MathMethod::MathML) => {
            |source, kind| crate::texmath::tex_to_annotated_mathml(source, kind).map(|_| ())
        }
        Some(MathMethod::Plain) => |source, _| crate::texmath::tex_to_inlines(source).map(|_| ()),
        _ => return,
    };
    for (source, reason) in crate::math::conversion_warnings_with(document, has_template, convert) {
        crate::math::warn_unconverted(context, &source, reason);
    }
}

pub struct HtmlWriter {
    format: &'static str,
    slides: Option<SlideFormat>,
}

impl HtmlWriter {
    pub const fn new(format: &'static str) -> Self {
        Self {
            format,
            slides: None,
        }
    }

    pub(crate) const fn for_slides(format: SlideFormat) -> Self {
        Self {
            format: format.name(),
            slides: Some(format),
        }
    }

    fn html5(&self) -> bool {
        self.slides
            .map_or(self.format != "html4", SlideFormat::is_html5)
    }

    /// The body without surrounding page markup, and its table of contents.
    pub(crate) fn body(
        &self,
        document: &Document,
        options: &FormatOptions,
        renderer: &mut Renderer<'_>,
        wants_contents: bool,
    ) -> Result<(Markup, Option<Markup>), FormatError> {
        let fail = |message: String| FormatError::new(self.format, message);
        let slide_level = crate::passes::effective_slide_level(document, options.slide_level);
        renderer.slide_level = slide_level;
        let section_level = if options.section_divs {
            i64::MAX
        } else if self.slides.is_some() {
            slide_level
        } else {
            i64::MIN
        };
        let untitled = Attr::empty();
        let flows = |section_level| {
            let mut builder = FlowBuilder::new(section_level);
            if options.number_sections {
                let heading = crate::passes::shallowest_heading(&document.blocks);
                // Untitled slides are numbered like headings.
                let untitled = self
                    .slides
                    .filter(|_| crate::slides::has_untitled_slide(document, slide_level))
                    .map(|_| slide_level);
                let shallowest = heading.into_iter().chain(untitled).min();
                builder = builder.number_from(&options.number_offset, shallowest);
            }
            if self.slides.is_some() {
                crate::slides::slide_flows(document, slide_level, &untitled, builder)
            } else {
                builder.build(document.blocks.iter().map(Source::Block))
            }
        };
        let mut out = Markup::default();
        // S5 has a menu of its own.
        let contents = if wants_contents && self.slides != Some(SlideFormat::S5) {
            let outline = contents::outline(&flows(i64::MAX).map_err(fail)?);
            contents::render(renderer, &outline)
        } else {
            None
        };
        renderer.flows(&flows(section_level).map_err(fail)?, &mut out);
        renderer.append_footnotes(&mut out);
        Ok((out, contents))
    }
}

impl Writer for HtmlWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if let SyntaxHighlighting::Style(style) = &options.syntax_highlighting
            && !crate::highlight::is_supported_style(style)
        {
            return Err(FormatError::new(
                self.format,
                format!("unsupported syntax-highlighting style {style:?}"),
            ));
        }
        warn_about_math(
            document,
            crate::template::is_wanted(options),
            options,
            context,
        );
        let repeated = RepeatedAttributes::default();
        let mut renderer =
            Renderer::new(self.format, self.html5(), self.slides, options, &repeated);
        let variables = template::begin(document, options, &mut renderer)?;
        let wants_contents = variables.is_some() && options.table_of_contents;
        let (body, contents) = self.body(document, options, &mut renderer, wants_contents)?;
        repeated.warn(context);
        let output = if let Some(mut variables) = variables {
            page::define_variables(
                &mut variables,
                document,
                &renderer,
                &crate::epub::source_name(context),
            );
            if let Some(contents) = contents {
                let contents = contents.into_doc(options.wrap);
                variables.define("table-of-contents", contents.clone());
                variables.define("toc", contents);
            }
            template::fill(self.format, options, variables, body.into_doc(options.wrap))?
        } else {
            let mut body = body.render_with_last_line_feeds(options.wrap, options.columns);
            // Filling lines takes one of the line feeds that end the text.
            if options.wrap == WrapMode::Auto && body.ends_with('\n') {
                body.pop();
            }
            if !body.ends_with('\n') {
                body.push('\n');
            }
            body
        };
        sink.write_main(output.as_bytes()).map_err(|error| {
            FormatError::new(self.format, format!("failed writing output: {error}"))
        })
    }
}
