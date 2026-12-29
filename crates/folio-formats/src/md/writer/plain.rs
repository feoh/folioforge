//! Plain text: the parts of its output that surround the body.
use super::{MarkdownWriter, Renderer, Variant};
use crate::layout::{Doc, Node, cat, cr};
use crate::markdown::MarkdownOptions;
use crate::registry::{BlockPosition, FormatError, FormatOptions};
use crate::template::{self, TemplateContext};
use folio_core::model::{Block, Document, Inline};
use folio_core::resource::ConversionContext;

const WRITER: MarkdownWriter = MarkdownWriter {
    format: "plain",
    variant: Variant::Plain,
};

fn extensions(options: &FormatOptions) -> Result<MarkdownOptions, FormatError> {
    MarkdownOptions::for_writer_format(WRITER.format)
        .and_then(|extensions| extensions.apply_overrides(&options.extensions))
        .map_err(|failure| FormatError::new(WRITER.format, failure.to_string()))
}

fn empty_uncolumned_table(table: &folio_core::model::Table) -> bool {
    table.columns.is_empty()
        && table.caption.short.as_ref().is_none_or(Vec::is_empty)
        && table.caption.long.is_empty()
        && crate::layout::blocks::all_rows(table).next().is_none()
}

/// Line ends that the document keeps from the code at its end. Those of code
/// without text belong to the gap before it, if there `is_text`.
fn trailing_code_line_breaks(blocks: &[Block], is_text: &dyn Fn() -> bool) -> usize {
    let trailing_code = match blocks.last() {
        Some(Block::CodeBlock(_, code)) => Some(code),
        // The marks of the quotation come between its lines and the gap.
        Some(Block::BlockQuote(inner)) => return trailing_code_line_breaks(inner, &|| false),
        Some(Block::Div(_, inner)) => {
            return trailing_code_line_breaks(inner, is_text);
        }
        Some(Block::BulletList(items) | Block::OrderedList(_, items)) => {
            return items
                .last()
                .map_or(0, |item| trailing_code_line_breaks(item, is_text));
        }
        Some(Block::DefinitionList(items)) => {
            return items
                .last()
                .and_then(|(_, definitions)| definitions.last())
                .map_or(0, |definition| {
                    trailing_code_line_breaks(definition, is_text)
                });
        }
        _ => None,
    };
    trailing_code.map_or(0, |code| {
        let text = code.trim_end_matches('\n');
        let line_ends = (code.len() - text.len()).saturating_sub(2);
        if line_ends > 0 && text.is_empty() && is_text() {
            0
        } else {
            line_ends
        }
    })
}

fn begins_with_leading_space_before_wide_word(blocks: &[Block], columns: usize) -> bool {
    let Some(Block::Plain(inlines) | Block::Para(inlines)) = blocks.first() else {
        return false;
    };
    let leading_spaces = inlines
        .iter()
        .take_while(|inline| matches!(inline, Inline::Space | Inline::SoftBreak))
        .count();
    if leading_spaces == 0 {
        return false;
    }
    let text = crate::layout::blocks::stringify(inlines);
    let first_word_start = text
        .find(|character: char| !character.is_whitespace())
        .unwrap_or(text.len());
    let leading_text = &text[..first_word_start];
    if !leading_text.chars().all(|character| character == ' ') {
        return false;
    }
    let first_word = text[first_word_start..]
        .split_whitespace()
        .next()
        .unwrap_or_default();
    crate::layout::width(first_word) + crate::layout::width(leading_text) > columns
}

/// A document as plain text.
pub(crate) fn render(
    document: &Document,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<String, FormatError> {
    let mut renderer = Renderer::new(&WRITER, options, extensions(options)?, context);
    // The notes of the metadata are written even if the rest is not.
    let metadata = template::metadata_context(document, options, &mut renderer)?;
    // The contents can take notes and link labels even if nothing prints them.
    let contents = options
        .table_of_contents
        .then(|| renderer.table_of_contents(document))
        .transpose()?;
    let mut variables = None;
    if template::is_wanted(options) {
        let title_block = title_block(&metadata);
        let variables = variables.insert(template::with_user_variables(metadata, options)?);
        if !document.metadata.is_empty() {
            variables.define("titleblock", title_block);
        }
        if let Some(contents) = contents {
            variables.define("toc", contents.clone());
            variables.define("table-of-contents", contents);
        }
    }
    let position = options.markup.reference_location;
    let blocks = renderer.without_bibliography(&document.blocks);
    let mut body = renderer.blocks_and_notes(blocks)?;
    if options.wrap == crate::writer::WrapMode::Auto
        && begins_with_leading_space_before_wide_word(blocks, options.columns)
        && matches!(body.nodes().first(), Some(Node::Space))
    {
        body.nodes_mut()[0] = Node::NewLine;
    }
    if renderer.ends_with_links && position == BlockPosition::Document {
        body = body.chomp();
    }
    // A blank line at the start merges with those of the template.
    if variables.is_none() {
        body = match body.nodes().first() {
            Some(Node::Blank(count)) if *count > 1 || body.nodes().len() == 1 => body,
            _ => body.trim_start_blanks(),
        };
    }
    let has_text = |body: &Doc| !body.render(None).trim().is_empty();
    let keep_final_table_gap = variables.is_none()
        && matches!(blocks.last(), Some(Block::Table(table)) if empty_uncolumned_table(table))
        && has_text(&body);
    let trailing_code_lines = if variables.is_none() {
        trailing_code_line_breaks(blocks, &|| has_text(&body))
    } else {
        0
    };
    let mut output = template::finish(WRITER.format, options, variables, body)?;
    if keep_final_table_gap {
        output.push('\n');
    }
    output.push_str(&"\n".repeat(trailing_code_lines));
    Ok(output)
}

/// The title, the authors and the date on lines of their own.
fn title_block(variables: &TemplateContext) -> Doc {
    let mut authors = Doc::default();
    for (index, author) in variables.texts("author").into_iter().enumerate() {
        if index > 0 {
            authors.push("; ");
        }
        authors.push(author);
    }
    let has_authors = !authors.is_empty();
    let date = variables.text("date").unwrap_or_default();
    // Without a date the line of the authors ends with a break of its own.
    let ending = (has_authors && date.is_empty())
        .then(cr)
        .unwrap_or_default();
    cat![
        variables.text("title").unwrap_or_default(),
        cr(),
        authors,
        cr(),
        date,
        ending,
    ]
}
