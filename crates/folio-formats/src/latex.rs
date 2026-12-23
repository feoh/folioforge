//! Native LaTeX adapters for the modeled document tree.
mod citations;
pub(crate) mod engine;
pub(crate) mod escape;
pub mod reader;
mod table;

use crate::registry::{
    ArtifactSink, FormatError, FormatOptions, SyntaxHighlighting, TopLevelDivision, Writer,
};
use engine::Engine;
use folio_core::model::{Block, Document};
use folio_core::resource::ConversionContext;

pub struct LatexWriter;

impl Writer for LatexWriter {
    fn supports_extension(&self, name: &str) -> bool {
        name == "smart"
    }

    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        validate_options(options)?;
        validate_standalone(document, options)?;
        let mut engine = Engine::new(options, None);
        let body = engine
            .blocks(&document.blocks)
            .render(render_width(options));
        engine.finish()?;
        let body = finish_body(document, options, "latex", body)?;
        let mut out = String::new();
        if options.standalone && !uses_template(options) {
            out.push_str(&preamble(document, options));
        }
        out.push_str(&body);
        if options.standalone && !uses_template(options) {
            if is_book(options) {
                out.push_str("\\backmatter\n");
            }
            out.push_str("\\end{document}\n");
        }
        sink.write_main(out.as_bytes())
            .map_err(|error| FormatError::new("latex", format!("failed writing output: {error}")))
    }
}

pub(crate) fn render_width(options: &FormatOptions) -> Option<usize> {
    (options.wrap == crate::writer::WrapMode::Auto).then_some(options.columns)
}

pub(crate) fn uses_template(options: &FormatOptions) -> bool {
    options.template != crate::template::TemplateOptions::default()
}

/// Apply a requested template and end the body with one line end.
pub(crate) fn finish_body(
    document: &Document,
    options: &FormatOptions,
    format: &str,
    mut body: String,
) -> Result<String, FormatError> {
    body.truncate(body.trim_end_matches('\n').len());
    if uses_template(options) {
        let mut template = options.template.clone();
        if let Some(method) = options.cite_method {
            template
                .variables
                .push((method.package().to_owned(), "true".to_owned()));
        }
        body = template
            .render(document, &body, format, options.standalone, |text| {
                escape::escape(text, escape::Context::Text)
            })
            .map_err(|error| FormatError::new(format, error.to_string()))?;
        body.truncate(body.trim_end_matches('\n').len());
    }
    body.push('\n');
    Ok(body)
}

fn is_book(options: &FormatOptions) -> bool {
    matches!(
        options.top_level_division,
        Some(TopLevelDivision::Part | TopLevelDivision::Chapter)
    )
}

/// Definitions for the commands the writer emits beyond LaTeX and the loaded
/// packages.
pub(crate) const SUPPORT_COMMANDS: &str = r"\providecommand{\tightlist}{\setlength{\itemsep}{0pt}\setlength{\parskip}{0pt}}
\newsavebox\pandocimagebox
\providecommand*\pandocbounded[1]{\sbox\pandocimagebox{#1}\ifdim\wd\pandocimagebox>\linewidth\resizebox{\linewidth}{!}{\usebox\pandocimagebox}\else\usebox\pandocimagebox\fi}
\providecommand{\pandocfootnotemark}[1]{\footnotemark}
\providecommand{\pandocfootnotetext}[2]{\footnotetext{#2}}
\providecommand{\passthrough}[1]{#1}
";

fn preamble(document: &Document, options: &FormatOptions) -> String {
    let mut out = String::from(if is_book(options) {
        "\\documentclass{book}\n"
    } else {
        "\\documentclass{article}\n"
    });
    out.push_str("\\usepackage{longtable,booktabs,array,calc,multirow,hyperref,graphicx}\n\\usepackage{amsmath,amssymb,soul,subcaption}\n");
    out.push_str(SUPPORT_COMMANDS);
    if !matches!(options.syntax_highlighting, SyntaxHighlighting::None)
        && has_code_blocks(&document.blocks)
    {
        match &options.syntax_highlighting {
            SyntaxHighlighting::Idiomatic => out.push_str("\\usepackage{listings}\n"),
            SyntaxHighlighting::Default | SyntaxHighlighting::Style(_) => {
                let style = match &options.syntax_highlighting {
                    SyntaxHighlighting::Style(style) => style.as_str(),
                    _ => "pygments",
                };
                out.push_str(&crate::highlight::latex_preamble(style));
                out.push_str("\\newcommand{\\VerbBar}{|}\n\\newcommand{\\VERB}{\\Verb[commandchars=\\\\\\{\\}]}\n");
            }
            SyntaxHighlighting::None => {}
        }
    }
    out.push_str(if options.number_sections {
        "\\setcounter{secnumdepth}{5}\n"
    } else {
        "\\setcounter{secnumdepth}{-\\maxdimen} % remove section numbering\n"
    });
    out.push_str("\\begin{document}\n");
    if is_book(options) {
        out.push_str("\\frontmatter\n");
    }
    if options.list_of_figures {
        out.push_str("\\listoffigures\n");
    }
    if options.list_of_tables {
        out.push_str("\\listoftables\n");
    }
    if is_book(options) {
        out.push_str("\\mainmatter\n");
    }
    out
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
    if options
        .extensions
        .iter()
        .any(|extension| extension.name != "raw_tex")
    {
        return Err(FormatError::new(
            "latex",
            "only the raw_tex extension override is supported",
        ));
    }
    Ok(())
}

fn validate_standalone(document: &Document, options: &FormatOptions) -> Result<(), FormatError> {
    if options.standalone && !document.metadata.is_empty() && !uses_template(options) {
        return Err(FormatError::new(
            "latex",
            "standalone output with metadata is unsupported without a template",
        ));
    }
    Ok(())
}

fn has_code_blocks(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::CodeBlock(_, _) => true,
        Block::BlockQuote(children) | Block::Div(_, children) => has_code_blocks(children),
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter().any(|item| has_code_blocks(item))
        }
        Block::DefinitionList(items) => items
            .iter()
            .flat_map(|(_, definitions)| definitions)
            .any(|definition| has_code_blocks(definition)),
        Block::Table(table) => {
            has_code_blocks(&table.caption.long)
                || table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
                    )
                    .chain(table.foot.rows.iter())
                    .flat_map(|row| row.cells.iter())
                    .any(|cell| has_code_blocks(&cell.blocks))
        }
        Block::Figure(_, caption, content) => {
            has_code_blocks(&caption.long) || has_code_blocks(content)
        }
        Block::Plain(_)
        | Block::Para(_)
        | Block::Header(_, _, _)
        | Block::LineBlock(_)
        | Block::RawBlock(_, _)
        | Block::HorizontalRule => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::BufferedOutput;
    use folio_core::model::{Attr, Inline, MetaValue};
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
    fn standalone_metadata_needs_a_template() {
        let mut document = Document::empty();
        document.metadata.insert(
            "title".into(),
            MetaValue::String("An unrendered title".into()),
        );
        let options = FormatOptions {
            standalone: true,
            ..FormatOptions::default()
        };
        assert!(write(&document, &options).is_err());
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
        assert!(output.starts_with("\\documentclass{article}"));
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
