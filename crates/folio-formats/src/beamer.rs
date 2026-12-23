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
            if options.list_of_figures {
                output.push_str("\\listoffigures\n");
            }
            if options.list_of_tables {
                output.push_str("\\listoftables\n");
            }
        }
        for (index, slide) in slides.iter().enumerate() {
            if index > 0 {
                output.push('\n');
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
                write_target(&attr.identifier, &mut output)?;
            }
            write_body(&slide.blocks, &mut output, options, context)?;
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

/// Write a slide's content. Headings below the slide level open titled boxes
/// that nest by heading level.
fn write_body(
    blocks: &[Block],
    output: &mut String,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<(), FormatError> {
    let mut open: Vec<(i64, &'static str)> = Vec::new();
    // A box follows a title directly but is set apart from anything else.
    let mut after_title = true;
    let mut rest = blocks;
    while let Some(block) = rest.first() {
        let Block::Header(level, attr, _) = block else {
            let count = rest
                .iter()
                .position(|block| matches!(block, Block::Header(..)))
                .unwrap_or(rest.len());
            output.push_str(&render_latex(
                &document_with_blocks(&rest[..count]),
                options,
                context,
            )?);
            rest = &rest[count..];
            after_title = false;
            continue;
        };
        while let Some((_, environment)) = open.last().filter(|(outer, _)| outer >= level) {
            output.push_str(&format!("\\end{{{environment}}}\n"));
            open.pop();
            after_title = false;
        }
        if !after_title {
            output.push('\n');
        }
        let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
        let environment = if has_class("alert") {
            "alertblock"
        } else if has_class("example") {
            "exampleblock"
        } else {
            "block"
        };
        let title = render_latex(
            &document_with_blocks(&[header_as_plain(block)]),
            options,
            context,
        )?;
        output.push_str(&format!("\\begin{{{environment}}}{{{}}}\n", title.trim()));
        write_target(&attr.identifier, output)?;
        open.push((*level, environment));
        rest = &rest[1..];
        after_title = true;
    }
    for (_, environment) in open.iter().rev() {
        output.push_str(&format!("\\end{{{environment}}}\n"));
    }
    Ok(())
}

fn write_target(identifier: &str, output: &mut String) -> Result<(), FormatError> {
    validate_label(identifier)?;
    if !identifier.is_empty() {
        output.push_str(&format!(
            "\\protect\\phantomsection\\label{{{identifier}}}\n"
        ));
    }
    Ok(())
}

fn validate_options(options: &FormatOptions) -> Result<(), FormatError> {
    let supported = FormatOptions {
        standalone: options.standalone,
        slide_level: options.slide_level,
        incremental: options.incremental,
        top_level_division: options.top_level_division,
        list_of_figures: options.list_of_figures,
        list_of_tables: options.list_of_tables,
        ..FormatOptions::default()
    };
    if options != &supported {
        return Err(FormatError::new(
            "beamer",
            "only standalone output, slide-level, top-level-division, incremental and list-of-figures/tables options are supported",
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
    fragment_options.incremental = Some(options.incremental.unwrap_or(false));
    LatexWriter.write(document, &fragment_options, context, &mut output)?;
    String::from_utf8(output.main)
        .map_err(|_| FormatError::new("beamer", "LaTeX writer produced invalid UTF-8"))
}
