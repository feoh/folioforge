//! HTML 4/5 writers and the HTML5-tree-based reader.

mod attributes;
mod code;
pub(crate) mod flow;
pub(crate) mod markup;
mod math_output;
mod reader;
pub(crate) mod render;
mod table;
mod tags;

use crate::registry::{
    ArtifactSink, FormatError, FormatOptions, MathMethod, SyntaxHighlighting, Writer,
};
use crate::slides::SlideFormat;
use flow::{FlowBuilder, Source};
use folio_core::model::{Attr, DiagnosticCode, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;
use markup::{Markup, escape_attribute, escape_text};
pub use reader::HtmlReader;
use render::Renderer;

fn append_math_bootstrap(out: &mut String, method: Option<&MathMethod>) {
    match method {
        Some(MathMethod::Katex { url }) => {
            let base = if url.is_empty() {
                "https://cdn.jsdelivr.net/npm/katex@latest/dist/".to_owned()
            } else {
                url.clone()
            };
            let script_url = escape_attribute(&format!("{base}katex.min.js"));
            let style_url = escape_attribute(&format!("{base}katex.min.css"));
            out.push_str(&format!(
                "<script defer=\"\" src=\"{script_url}\"></script><script>document.addEventListener(\"DOMContentLoaded\", function () {{\n var mathElements = document.getElementsByClassName(\"math\");\n var macros = [];\n for (var i = 0; i < mathElements.length; i++) {{\n  var texText = mathElements[i].firstChild;\n  if (mathElements[i].tagName == \"SPAN\") {{\n   katex.render(texText.data, mathElements[i], {{\n    displayMode: mathElements[i].classList.contains('display'),\n    throwOnError: false,\n    macros: macros,\n    fleqn: false\n   }});\n}}}});\n</script><link rel=\"stylesheet\" href=\"{style_url}\" />"
            ));
        }
        Some(MathMethod::MathJax { url }) => {
            let src = if url.is_empty() {
                "https://cdn.jsdelivr.net/npm/mathjax@4/tex-chtml.js"
            } else {
                url
            };
            let escaped = escape_attribute(src);
            out.push_str(&format!(
                "<script defer=\"\" src=\"{escaped}\" type=\"text/javascript\"></script>"
            ));
        }
        _ => {}
    }
}

/// Render outline entries as nested lists of links.
fn toc_list(
    renderer: &mut Renderer<'_>,
    entries: &[crate::passes::SectionEntry],
    out: &mut Markup,
) {
    out.open("ul", &[]);
    out.newline();
    let mut index = 0;
    while index < entries.len() {
        let entry = &entries[index];
        let end = entries[index + 1..]
            .iter()
            .position(|other| other.level <= entry.level)
            .map_or(entries.len(), |length| index + 1 + length);
        out.open("li", &[]);
        if !entry.identifier.is_empty() {
            out.open(
                "a",
                &[
                    ("href".into(), format!("#{}", entry.identifier)),
                    ("id".into(), format!("toc-{}", entry.identifier)),
                ],
            );
        }
        if let Some(number) = &entry.number {
            out.open("span", &[("class".into(), "toc-section-number".into())]);
            out.text(&crate::passes::number_text(number));
            out.close("span");
            out.space();
        }
        renderer.inlines(&without_links_and_notes(&entry.title), out);
        if !entry.identifier.is_empty() {
            out.close("a");
        }
        if index + 1 < end {
            out.newline();
            toc_list(renderer, &entries[index + 1..end], out);
        }
        out.close("li");
        out.newline();
        index = end;
    }
    out.close("ul");
}

pub(crate) fn without_links_and_notes(inlines: &[Inline]) -> Vec<Inline> {
    let mut output = Vec::new();
    for inline in inlines {
        match inline {
            Inline::Note(_) => {}
            Inline::Link(_, children, _) => output.extend(without_links_and_notes(children)),
            Inline::Emph(children) => output.push(Inline::Emph(without_links_and_notes(children))),
            Inline::Strong(children) => {
                output.push(Inline::Strong(without_links_and_notes(children)));
            }
            Inline::Underline(children) => {
                output.push(Inline::Underline(without_links_and_notes(children)));
            }
            Inline::Strikeout(children) => {
                output.push(Inline::Strikeout(without_links_and_notes(children)));
            }
            Inline::Superscript(children) => {
                output.push(Inline::Superscript(without_links_and_notes(children)));
            }
            Inline::Subscript(children) => {
                output.push(Inline::Subscript(without_links_and_notes(children)));
            }
            Inline::SmallCaps(children) => {
                output.push(Inline::SmallCaps(without_links_and_notes(children)));
            }
            Inline::Quoted(kind, children) => {
                output.push(Inline::Quoted(*kind, without_links_and_notes(children)));
            }
            Inline::Cite(citations, children) => {
                output.push(Inline::Cite(
                    citations.clone(),
                    without_links_and_notes(children),
                ));
            }
            Inline::Span(attr, children) => {
                output.push(Inline::Span(
                    Attr {
                        identifier: String::new(),
                        ..attr.clone()
                    },
                    without_links_and_notes(children),
                ));
            }
            other => output.push(other.clone()),
        }
    }
    output
}

fn metadata_plain(value: &MetaValue) -> String {
    match value {
        MetaValue::String(value) => value.clone(),
        MetaValue::Inlines(inlines) => render::plain_text(inlines),
        MetaValue::List(values) => values
            .iter()
            .map(metadata_plain)
            .collect::<Vec<_>>()
            .join(", "),
        MetaValue::Bool(value) => value.to_string(),
        MetaValue::Map(_) | MetaValue::Blocks(_) => String::new(),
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

    /// Render the document body without surrounding page markup.
    fn body(
        &self,
        document: &Document,
        options: &FormatOptions,
        renderer: &mut Renderer<'_>,
    ) -> Result<String, FormatError> {
        let fail = |message: String| FormatError::new(self.format, message);
        let slide_level = i64::from(crate::passes::effective_slide_level(
            document,
            options.slide_level,
        ));
        renderer.slide_level = slide_level;
        let section_level = if options.section_divs {
            i64::MAX
        } else if self.slides.is_some() {
            slide_level
        } else {
            i64::MIN
        };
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
        let untitled = Attr::empty();
        let flows = if self.slides.is_some() {
            crate::slides::slide_flows(document, slide_level, &untitled, builder)
        } else {
            builder.build(document.blocks.iter().map(Source::Block))
        }
        .map_err(fail)?;
        let mut out = Markup::default();
        if options.standalone && options.table_of_contents {
            let entries = crate::passes::build_section_outline_with_offset(
                document,
                options.number_sections,
                &options.number_offset,
            )
            .into_iter()
            .filter(|entry| {
                usize::try_from(entry.level).is_ok_and(|level| level <= options.toc_depth)
            })
            .collect::<Vec<_>>();
            if !entries.is_empty() {
                let mut attributes = vec![("id".into(), "TOC".into())];
                if self.html5() {
                    attributes.push(("role".into(), "doc-toc".into()));
                }
                let tag = if self.html5() { "nav" } else { "div" };
                out.open(tag, &attributes);
                out.newline();
                toc_list(renderer, &entries, &mut out);
                out.newline();
                out.close(tag);
                out.newline();
            }
        }
        renderer.flows(&flows, &mut out);
        let mut footnotes = Markup::default();
        renderer.footnotes(&mut footnotes);
        if !footnotes.is_empty() {
            out.newline();
            out.append(footnotes);
        }
        if let Some(error) = renderer.error.take() {
            return Err(error);
        }
        let mut body = out.render(options.wrap, options.columns);
        if !body.is_empty() || !options.standalone {
            body.push('\n');
        }
        Ok(body)
    }

    fn warn_about_math(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) {
        match options.math_method {
            None | Some(MathMethod::MathML) => {
                for (source, error) in
                    crate::math::conversion_warnings_with(document, |source, kind| {
                        crate::texmath::tex_to_annotated_mathml(source, kind).map(|_| ())
                    })
                {
                    context.warn(
                        DiagnosticCode::MathConversionFallback,
                        format!("Could not convert TeX math {source:?}; rendering as TeX"),
                        Some(error),
                    );
                }
            }
            Some(MathMethod::Plain) => {
                for (source, error) in
                    crate::math::conversion_warnings_with(document, |source, _| {
                        crate::texmath::tex_to_inlines(source).map(|_| ())
                    })
                {
                    context.warn(
                        DiagnosticCode::MathConversionFallback,
                        format!("Could not convert TeX math {source}, rendering as TeX"),
                        Some(error),
                    );
                }
            }
            _ => {}
        }
    }

    fn page_start(
        &self,
        document: &Document,
        options: &FormatOptions,
        has_highlight: bool,
    ) -> String {
        let title = document
            .metadata
            .get("title")
            .map(metadata_plain)
            .unwrap_or_default();
        let mut out = String::from(if self.html5() {
            "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>"
        } else {
            "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=utf-8\" /><title>"
        });
        out.push_str(&escape_text(&title));
        out.push_str("</title>");
        if has_highlight {
            let style = match &options.syntax_highlighting {
                SyntaxHighlighting::Style(style) => style.as_str(),
                _ => "pygments",
            };
            out.push_str("<style>");
            out.push_str(crate::highlight::html_stylesheet(style));
            out.push_str("</style>");
        }
        append_math_bootstrap(&mut out, options.math_method.as_ref());
        out.push_str("</head><body>");
        out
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
        self.warn_about_math(document, options, context);
        let mut renderer = Renderer::new(self.format, self.html5(), self.slides, options);
        let body = self.body(document, options, &mut renderer)?;
        let output = if options.standalone {
            format!(
                "{}{body}</body></html>",
                self.page_start(document, options, renderer.has_highlight)
            )
        } else {
            body
        };
        sink.write_main(output.as_bytes()).map_err(|error| {
            FormatError::new(self.format, format!("failed writing output: {error}"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::append_math_bootstrap;
    use crate::registry::MathMethod;

    #[test]
    fn katex_bootstrap_uses_pinned_default_resources() {
        let mut html = String::new();
        append_math_bootstrap(&mut html, Some(&MathMethod::Katex { url: String::new() }));
        assert!(html.contains("https://cdn.jsdelivr.net/npm/katex@latest/dist/katex.min.js"));
        assert!(html.contains("https://cdn.jsdelivr.net/npm/katex@latest/dist/katex.min.css"));
        assert!(html.contains("katex.render(texText.data, mathElements[i]"));
    }

    #[test]
    fn mathjax_bootstrap_uses_pinned_default_resource() {
        let mut html = String::new();
        append_math_bootstrap(&mut html, Some(&MathMethod::MathJax { url: String::new() }));
        assert!(html.contains("src=\"https://cdn.jsdelivr.net/npm/mathjax@4/tex-chtml.js\""));
    }

    #[test]
    fn mathjax_bootstrap_preserves_safe_custom_url() {
        let mut html = String::new();
        append_math_bootstrap(
            &mut html,
            Some(&MathMethod::MathJax {
                url: "https://example.test/math.js?theme=light&v=1".into(),
            }),
        );
        assert!(html.contains("src=\"https://example.test/math.js?theme=light&amp;v=1\""));
        assert!(html.contains("type=\"text/javascript\""));
    }

    #[test]
    fn katex_bootstrap_escapes_custom_resource_urls() {
        let mut html = String::new();
        append_math_bootstrap(
            &mut html,
            Some(&MathMethod::Katex {
                url: "https://example.test/katex?theme=\"dark\"&v=1/".into(),
            }),
        );
        assert!(
            html.contains("https://example.test/katex?theme=&quot;dark&quot;&amp;v=1/katex.min.js")
        );
    }
}
