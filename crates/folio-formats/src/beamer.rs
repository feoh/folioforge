//! Native Beamer slide writer built on the shared slide outline.
use crate::latex::LatexWriter;
use crate::passes::{SlideKind, effective_slide_level, split_into_slides};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document};
use folio_core::resource::ConversionContext;

pub struct BeamerWriter;

impl Writer for BeamerWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        validate_options(options)?;
        let level = effective_slide_level(document, options.slide_level);
        let slides = split_into_slides(document, level);
        let mut output = String::new();
        if options.standalone {
            output.push_str("\\documentclass{beamer}\n\\usepackage{graphicx}\n\\begin{document}\n");
        }
        for (index, slide) in slides.iter().enumerate() {
            if index > 0 {
                output.push('\n');
            }
            if !slide.section_path.is_empty() {
                let section_doc = document_with_blocks(&slide.section_path);
                output.push_str(&render_latex(&section_doc, options, context)?);
            }
            if matches!(slide.kind, SlideKind::Title | SlideKind::Section) {
                if let Some(title) = &slide.title {
                    output.push_str(&render_latex(
                        &document_with_blocks(std::slice::from_ref(title)),
                        options,
                        context,
                    )?);
                    if !slide.blocks.is_empty() || !slide.notes.is_empty() {
                        output.push('\n');
                    }
                }
                if slide.blocks.is_empty() && slide.notes.is_empty() {
                    continue;
                }
            }
            output.push_str("\\begin{frame}");
            if let Some(title) = &slide.title {
                let title_doc = document_with_blocks(&[header_as_plain(title)]);
                let title_text = render_latex(&title_doc, options, context)?;
                output.push('{');
                output.push_str(title_text.trim());
                output.push('}');
            }
            output.push('\n');
            if slide.kind == SlideKind::Content
                && let Some(Block::Header(_, attr, _)) = &slide.title
            {
                validate_label(&attr.identifier)?;
                if !attr.identifier.is_empty() {
                    output.push_str("\\protect\\phantomsection\\label{");
                    output.push_str(&attr.identifier);
                    output.push_str("}\n");
                }
            }
            output.push_str(&render_latex(
                &document_with_blocks(&slide.blocks),
                options,
                context,
            )?);
            for notes in &slide.notes {
                output.push('\n');
                output.push_str("\\note{");
                output
                    .push_str(render_latex(&document_with_blocks(notes), options, context)?.trim());
                output.push_str("}\n");
            }
            output.push_str("\\end{frame}\n");
        }
        if options.standalone {
            output.push_str("\\end{document}\n");
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("beamer", format!("failed writing output: {error}")))
    }
}

fn validate_options(options: &FormatOptions) -> Result<(), FormatError> {
    let supported = FormatOptions {
        standalone: options.standalone,
        slide_level: options.slide_level,
        ..FormatOptions::default()
    };
    if options != &supported {
        return Err(FormatError::new(
            "beamer",
            "only standalone output and slide-level options are supported",
        ));
    }
    Ok(())
}

fn document_with_blocks(blocks: &[Block]) -> Document {
    let mut document = Document::empty();
    document.blocks = blocks.to_vec();
    document
}

fn validate_label(label: &str) -> Result<(), FormatError> {
    if label.is_empty()
        || label.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, ':' | '.' | '_' | '-')
        })
    {
        Ok(())
    } else {
        Err(FormatError::new(
            "beamer",
            "header identifiers may contain only ASCII letters, digits, colon, period, underscore, or hyphen",
        ))
    }
}

fn header_as_plain(block: &Block) -> Block {
    match block {
        Block::Header(_, _, title) => Block::Plain(title.clone()),
        other => other.clone(),
    }
}

fn render_latex(
    document: &Document,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<String, FormatError> {
    let mut output = crate::registry::BufferedOutput::default();
    let mut fragment_options = options.clone();
    fragment_options.standalone = false;
    LatexWriter.write(document, &fragment_options, context, &mut output)?;
    String::from_utf8(output.main)
        .map_err(|_| FormatError::new("beamer", "LaTeX writer produced invalid UTF-8"))
}
