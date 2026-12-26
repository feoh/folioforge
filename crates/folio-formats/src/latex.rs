//! Native LaTeX adapters for the modeled document tree.
pub(crate) mod citations;
pub(crate) mod engine;
pub(crate) mod escape;
pub mod reader;
pub(crate) use reader::is_symbol;
pub(crate) mod table;
pub(crate) mod variables;

use crate::layout::blocks::wrap_columns;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, SyntaxHighlighting, Writer};
use crate::template;
use engine::Engine;
use escape::decompose_text;
use folio_core::model::{Block, Document, Inline};
use folio_core::resource::ConversionContext;

pub struct LatexWriter;

impl Writer for LatexWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        validate_options(options)?;
        let options = &variables::effective_options(document, options);
        let decomposed = options.markup.ascii.then(|| decompose_text(document));
        let document = decomposed.as_ref().unwrap_or(document);
        let (document, bibliography_title) =
            citations::without_references(document, options.cite_method);
        let document = document.as_ref();
        let mut engine = Engine::new(options, None);
        let mut variables = template::begin(document, options, &mut engine)?;
        let has_leading_space = matches!(
            document.blocks.first(),
            Some(Block::Plain(inlines) | Block::Para(inlines))
                if matches!(inlines.first(), Some(Inline::Space))
        );
        let mut body = engine.sections(&document.blocks);
        if has_leading_space {
            body.break_initial_overwide_leading_space(wrap_columns(options));
        }
        let body = body.render(wrap_columns(options));
        if let Some(variables) = &mut variables {
            if let Some(title) = &bibliography_title {
                let title = template::FragmentWriter::inlines(&mut engine, title)?;
                variables.define("biblio-title", title);
            }
            variables::define(variables, document, options, &engine);
        }
        engine.finish()?;
        let output = template::finish_text("latex", options, variables, &body, Default::default())?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("latex", format!("failed writing output: {error}")))
    }
}

fn validate_options(options: &FormatOptions) -> Result<(), FormatError> {
    if let SyntaxHighlighting::Style(style) = &options.syntax_highlighting
        && !crate::highlight::is_supported_style(style)
    {
        return Err(FormatError::new(
            "latex",
            format!("unsupported syntax-highlighting style {style:?}"),
        ));
    }
    if options.pdf_engine.is_some() {
        return Err(FormatError::new(
            "latex",
            "PDF engine options are unsupported",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::BufferedOutput;
    use folio_core::model::{Attr, Block, Inline};
    use folio_core::resource::ResourceOptions;

    fn write(document: &Document, options: &FormatOptions) -> Result<String, FormatError> {
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: ".".into(),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let mut output = BufferedOutput::default();
        LatexWriter.write(document, options, &mut context, &mut output)?;
        Ok(String::from_utf8(output.main).unwrap())
    }

    fn fragment(blocks: Vec<Block>) -> String {
        let mut document = Document::empty();
        document.blocks = blocks;
        write(&document, &FormatOptions::default()).unwrap()
    }

    #[test]
    fn code_cannot_close_its_own_environment() {
        let output = fragment(vec![Block::CodeBlock(
            Attr::empty(),
            "safe\\end{verbatim}\\input{secret}".into(),
        )]);
        assert!(output.contains("\\textbackslash{}end\\{verbatim\\}"));
        assert!(!output.contains("\\begin{verbatim}"));
    }

    #[test]
    fn raw_tex_is_kept_and_other_raw_formats_are_dropped() {
        let output = fragment(vec![
            Block::RawBlock("latex".into(), "\\input{secret}".into()),
            Block::RawBlock("html".into(), "<b>drop</b>".into()),
            Block::Para(vec![Inline::Str("after".into())]),
        ]);
        assert_eq!(output, "\\input{secret}\n\nafter\n");
    }

    #[test]
    fn standalone_output_wraps_the_body_in_a_document() {
        let options = FormatOptions {
            standalone: true,
            ..FormatOptions::default()
        };
        let output = write(&Document::empty(), &options).unwrap();
        assert!(output.contains("\n\\begin{document}\n"));
        assert!(output.ends_with("\\end{document}\n"));
    }

    #[test]
    fn deep_lists_and_large_start_numbers_are_written() {
        let mut blocks = vec![Block::Plain(vec![Inline::Str("item".into())])];
        for _ in 0..40 {
            blocks = vec![Block::OrderedList(
                folio_core::model::ListAttributes {
                    start: i64::MAX,
                    style: folio_core::model::ListNumberStyle::Decimal,
                    delimiter: folio_core::model::ListNumberDelimiter::Period,
                },
                vec![blocks],
            )];
        }
        assert!(fragment(blocks).contains("\\setcounter{enumxl}"));
    }
}
