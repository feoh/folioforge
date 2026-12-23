//! Native reStructuredText writer, plus the [`reader`].
//!
//! Unsupported raw spans are omitted; references, substitutions and notes are
//! collected and emitted as document-level definitions.
mod reader;

pub use reader::{MAX_EXPANDED_BYTES, RstReader};
pub(crate) use reader::{escape_uri, is_uri};

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Block, Document, Inline, ListNumberDelimiter, ListNumberStyle, MetaValue, Row, Table,
};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;
use unicode_width::UnicodeWidthStr;

pub struct RstWriter;

impl Writer for RstWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        validate_targets_blocks(&document.blocks)?;
        if let Some(MetaValue::Inlines(title)) = document.metadata.get("title") {
            validate_targets_inlines(title)?;
        }
        validate_table_shapes(&document.blocks)?;
        let mut state = State::default();
        let mut output = String::new();
        let mut blocks = Vec::new();
        let blocks = if options.standalone {
            blocks.extend_from_slice(&document.blocks);
            close_level_gaps(&mut blocks);
            &blocks
        } else {
            &document.blocks
        };
        render_blocks(blocks, &mut output, 0, &mut state);
        if options.standalone && options.number_sections {
            output = format!(
                ".. section-numbering::\n\n{}",
                output.trim_start_matches('\n')
            );
        }
        if let Some(title) = document.metadata.get("title") {
            let title = meta_text(title);
            if !title.is_empty() {
                output = format!(
                    "{}\n{}\n\n{}",
                    title,
                    "=".repeat(title.width()),
                    output.trim_start_matches('\n')
                );
            }
        }
        output = output.trim_end().to_owned();
        for (target, url) in state.targets {
            if !output.is_empty() {
                output.push_str("\n\n");
            }
            output.push_str(&format!(".. _{}: {}", target, url));
        }
        for (number, note) in state.notes.iter().enumerate() {
            if !output.is_empty() {
                output.push_str("\n\n");
            }
            output.push_str(&format!(".. [{}]\n   {}", number + 1, note));
        }
        for (name, url) in state.substitutions {
            if !output.is_empty() {
                output.push_str("\n\n");
            }
            output.push_str(&format!(".. |{}| {}", name, url));
        }
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("rst", format!("failed writing output: {error}")))
    }
}

/// The identifier Pandoc derives from a title, before it is made unique.
fn automatic_identifier(title: &[Inline]) -> String {
    let identifier = crate::tiki::identifiers::inline_list_to_identifier(Default::default(), title);
    if identifier.is_empty() {
        "section".into()
    } else {
        identifier
    }
}

/// A complete reStructuredText document may not skip heading levels, so each
/// heading becomes one level deeper than the section that contains it.
fn close_level_gaps(blocks: &mut [Block]) {
    let mut open: Vec<i64> = Vec::new();
    for block in blocks {
        if let Block::Header(level, _, _) = block {
            while open.last().is_some_and(|outer| outer >= level) {
                open.pop();
            }
            open.push(*level);
            *level = i64::try_from(open.len()).unwrap_or(i64::MAX);
        }
    }
}

fn validate_targets_blocks(blocks: &[Block]) -> Result<(), FormatError> {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                validate_targets_inlines(inlines)?;
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    validate_targets_inlines(line)?;
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                validate_targets_blocks(children)?;
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    validate_targets_blocks(item)?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    validate_targets_inlines(term)?;
                    for definition in definitions {
                        validate_targets_blocks(definition)?;
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                if let Some(short) = &caption.short {
                    validate_targets_inlines(short)?;
                }
                validate_targets_blocks(&caption.long)?;
                validate_targets_blocks(content)?;
            }
            Block::Table(table) => {
                for cell in table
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
                    .flat_map(|row| &row.cells)
                {
                    validate_targets_blocks(&cell.blocks)?;
                }
                if let Some(short) = &table.caption.short {
                    validate_targets_inlines(short)?;
                }
                validate_targets_blocks(&table.caption.long)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_targets_inlines(inlines: &[Inline]) -> Result<(), FormatError> {
    for inline in inlines {
        match inline {
            Inline::Link(_, children, target) | Inline::Image(_, children, target) => {
                if target
                    .url
                    .chars()
                    .any(|ch| ch.is_control() || matches!(ch, '<' | '>' | '`' | '\\'))
                {
                    return Err(FormatError::new(
                        "rst",
                        "link and image targets containing control or reStructuredText delimiter characters are unsupported",
                    ));
                }
                validate_targets_inlines(children)?;
            }
            Inline::Note(blocks) => validate_targets_blocks(blocks)?,
            Inline::Emph(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Underline(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Cite(_, children) => validate_targets_inlines(children)?,
            _ => {}
        }
    }
    Ok(())
}

fn validate_table_shapes(blocks: &[Block]) -> Result<(), FormatError> {
    for block in blocks {
        match block {
            Block::Table(table) => {
                let rows = table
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
                    .collect::<Vec<_>>();
                let mut grid = table.columns.iter().any(|column| column.width.is_some())
                    || table.caption.short.is_some()
                    || !table.caption.long.is_empty();
                for row in &rows {
                    grid |= row.cells.iter().any(|cell| {
                        cell.blocks.iter().any(|block| match block {
                            Block::Plain(inlines) | Block::Para(inlines) => {
                                inlines.iter().any(|inline| {
                                    matches!(inline, Inline::SoftBreak | Inline::LineBreak)
                                })
                            }
                            _ => true,
                        })
                    });
                }
                for row in &rows {
                    let covered_columns = row.cells.iter().try_fold(0usize, |sum, cell| {
                        usize::try_from(cell.column_span)
                            .ok()
                            .and_then(|span| sum.checked_add(span))
                    });
                    if covered_columns != Some(table.columns.len())
                        || row.cells.iter().any(|cell| {
                            cell.row_span != 1
                                || cell.column_span < 1
                                || (cell.column_span != 1
                                    && (!grid
                                        || cell.blocks.iter().any(|block| match block {
                                            Block::Plain(inlines) | Block::Para(inlines) => {
                                                inlines.iter().any(|inline| {
                                                    matches!(
                                                        inline,
                                                        Inline::SoftBreak | Inline::LineBreak
                                                    )
                                                })
                                            }
                                            _ => true,
                                        })))
                                || cell.blocks.iter().any(|block| {
                                    !matches!(
                                        block,
                                        Block::Plain(_) | Block::Para(_) | Block::CodeBlock(_, _)
                                    )
                                })
                        })
                    {
                        return Err(FormatError::new(
                            "rst",
                            "table row widths, row spans, non-grid column spans, multiline spanned cells, and unsupported table cell blocks are unsupported",
                        ));
                    }
                    for cell in &row.cells {
                        for block in &cell.blocks {
                            match block {
                                Block::Plain(inlines) | Block::Para(inlines) => {
                                    validate_table_inlines(inlines)?
                                }
                                Block::CodeBlock(_, _) => {}
                                _ => unreachable!(
                                    "unsupported table cell blocks were rejected above"
                                ),
                            }
                        }
                    }
                }
                validate_spanned_proportional_widths(table, &rows)?;
                if let Some(caption) = &table.caption.short {
                    validate_table_inlines(caption)?;
                }
                for block in &table.caption.long {
                    match block {
                        Block::Plain(inlines) | Block::Para(inlines) => {
                            validate_table_inlines(inlines)?
                        }
                        _ => {
                            return Err(FormatError::new(
                                "rst",
                                "table captions must contain only paragraph blocks",
                            ));
                        }
                    }
                }
                validate_table_shapes(&table.caption.long)?;
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                validate_table_shapes(children)?
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    validate_table_shapes(item)?;
                }
            }
            Block::DefinitionList(items) => {
                for (_, definitions) in items {
                    for definition in definitions {
                        validate_table_shapes(definition)?;
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                validate_table_shapes(&caption.long)?;
                validate_table_shapes(content)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_spanned_proportional_widths(table: &Table, rows: &[&Row]) -> Result<(), FormatError> {
    if !rows
        .iter()
        .any(|row| row.cells.iter().any(|cell| cell.column_span > 1))
    {
        return Ok(());
    }
    let has_explicit_widths = table.columns.iter().any(|column| column.width.is_some());
    if !has_explicit_widths {
        return Ok(());
    }
    if table.columns.iter().any(|column| column.width.is_none()) {
        return Err(FormatError::new(
            "rst",
            "column spans with mixed explicit and default column widths are unsupported",
        ));
    }

    let mut spanned_columns = vec![false; table.columns.len()];
    for row in rows {
        let mut column = 0;
        for cell in &row.cells {
            let span = cell.column_span as usize;
            if span > 1 {
                spanned_columns[column..column + span].fill(true);
            }
            column += span;
        }
    }
    let widths = table
        .columns
        .iter()
        .zip(spanned_columns)
        .map(|(column, spanned)| {
            proportional_column_width(column.width.expect("all widths are explicit"), spanned)
        })
        .collect::<Vec<_>>();
    for row in rows {
        let mut column = 0;
        for cell in &row.cells {
            let span = cell.column_span as usize;
            let available = if span == 1 {
                widths[column]
            } else {
                widths[column..column + span].iter().sum::<usize>() + 3 * (span - 1)
            };
            let required = cell_lines(cell)
                .iter()
                .map(|line| line.width())
                .max()
                .unwrap_or(0);
            if required > available {
                return Err(FormatError::new(
                    "rst",
                    "column span with overflowing content under explicit proportions is unsupported",
                ));
            }
            column += span;
        }
    }
    Ok(())
}

fn proportional_column_width(proportion: f64, spanned: bool) -> usize {
    // Pandoc's default reStructuredText line width is 72 columns; three columns
    // of that allocation are consumed by grid-cell borders/padding.
    let normalized = if proportion.is_finite() {
        proportion.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let width = ((normalized * 72.0 - 3.0).floor() as usize).clamp(1, 69);
    // Pandoc budgets two additional columns per spanned proportional column.
    width + usize::from(spanned) * 2
}

fn validate_table_inlines(inlines: &[Inline]) -> Result<(), FormatError> {
    for inline in inlines {
        match inline {
            Inline::Image(_, _, _) | Inline::Note(_) => {
                return Err(FormatError::new(
                    "rst",
                    "table images and notes are unsupported because their references cannot be preserved",
                ));
            }
            Inline::Emph(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Underline(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _) => validate_table_inlines(children)?,
            _ => {}
        }
    }
    Ok(())
}

#[derive(Default)]
struct State {
    targets: BTreeMap<String, String>,
    substitutions: BTreeMap<String, String>,
    notes: Vec<String>,
}

fn render_blocks(blocks: &[Block], out: &mut String, indent: usize, state: &mut State) {
    for block in blocks {
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push_str("\n\n");
        }
        let pad = " ".repeat(indent);
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                out.push_str(&pad);
                render_inlines(inlines, out, state);
            }
            Block::Header(level, attr, inlines) => {
                let title = inline_text(inlines);
                // Docutils derives this target from the title by itself.
                if !attr.identifier.is_empty() && attr.identifier != automatic_identifier(inlines) {
                    let quote = if attr.identifier.contains(':') {
                        "`"
                    } else {
                        ""
                    };
                    out.push_str(&format!(".. _{quote}{}{quote}:\n\n", attr.identifier));
                }
                out.push_str(&pad);
                out.push_str(&title);
                out.push('\n');
                let marker = match level {
                    1 => '=',
                    2 => '-',
                    3 => '~',
                    4 => '^',
                    5 => '\'',
                    _ => ' ',
                };
                out.push_str(&pad);
                out.push_str(&marker.to_string().repeat(title.width().max(1)));
            }
            Block::CodeBlock(attr, code) => {
                if let Some(language) = attr.classes.first() {
                    out.push_str(&format!("{}.. code:: {}\n\n", pad, language));
                    for line in code.lines() {
                        out.push_str(&format!("{}   {}\n", pad, line));
                    }
                    if code.is_empty() {
                        out.push_str(&format!("{}   \n", pad));
                    }
                    out.pop();
                } else {
                    out.push_str(&format!("{}::", pad));
                    for (index, line) in code.lines().enumerate() {
                        if index == 0 {
                            out.push_str(&format!("\n\n{}   {}", pad, line));
                        } else {
                            out.push_str(&format!("\n{}   {}", pad, line));
                        }
                    }
                    if code.is_empty() {
                        out.push_str(&format!("\n\n{}   ", pad));
                    }
                }
            }
            Block::BulletList(items) => render_list(items, false, out, indent, state),
            Block::OrderedList(attrs, items) => render_ordered(attrs, items, out, indent, state),
            Block::BlockQuote(children) => {
                out.push_str(&pad);
                render_blocks(children, out, indent + 3, state);
            }
            Block::Div(attr, children) => {
                let directive = attr
                    .classes
                    .first()
                    .map(String::as_str)
                    .unwrap_or("container");
                out.push_str(&format!("{}.. {}::", pad, directive));
                if !attr.identifier.is_empty() {
                    out.push_str(&format!("\n{}   :name: {}", pad, attr.identifier));
                }
                out.push_str("\n\n");
                render_blocks(children, out, indent + 3, state);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    out.push_str(&format!("{}| ", pad));
                    render_inlines(line, out, state);
                    out.push('\n');
                }
            }
            Block::HorizontalRule => out.push_str(&format!("{}----", pad)),
            Block::DefinitionList(items) => {
                for (term, defs) in items {
                    out.push_str(&pad);
                    render_inlines(term, out, state);
                    out.push_str("\n\n");
                    for def in defs {
                        render_blocks(def, out, indent + 3, state);
                        out.push('\n');
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                render_blocks(content, out, indent, state);
                if !caption.long.is_empty() {
                    out.push_str("\n\n");
                    render_blocks(&caption.long, out, indent, state);
                }
            }
            Block::RawBlock(format, text) => {
                out.push_str(&format!("{}.. raw:: {}\n\n", pad, format));
                for line in text.lines() {
                    out.push_str(&format!("{}   {}\n", pad, line));
                }
                out.pop();
            }
            Block::Table(table) => render_table(table, out, indent),
        }
    }
}

fn render_table(table: &Table, out: &mut String, indent: usize) {
    let mut rows = Vec::new();
    rows.extend(table.head.rows.iter());
    for body in &table.bodies {
        rows.extend(body.intermediate_head.iter());
        rows.extend(body.body_rows.iter());
    }
    rows.extend(table.foot.rows.iter());
    let columns = table.columns.len();
    if columns == 0 {
        return;
    }
    let values = rows
        .iter()
        .map(|row| {
            row.cells
                .iter()
                .take(columns)
                .map(cell_lines)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let grid = table.columns.iter().any(|column| column.width.is_some())
        || table.caption.short.is_some()
        || !table.caption.long.is_empty()
        || values.iter().flatten().any(|cell| cell.len() > 1);
    let mut widths = vec![1; columns];
    for (row_index, row) in values.iter().enumerate() {
        let mut column = 0;
        for (cell_index, cell) in row.iter().enumerate() {
            let span = rows[row_index].cells[cell_index].column_span as usize;
            for line in cell {
                if span == 1 {
                    widths[column] = widths[column].max(line.width());
                } else {
                    let per_column = line.width().div_ceil(span);
                    for width in &mut widths[column..column + span] {
                        *width = (*width).max(per_column);
                    }
                }
            }
            column += span;
        }
    }
    if grid {
        let mut spanned_columns = vec![false; columns];
        for row in &rows {
            let mut start = 0;
            for cell in &row.cells {
                let end = start + cell.column_span as usize;
                if cell.column_span > 1 {
                    spanned_columns[start..end].fill(true);
                }
                start = end;
            }
        }
        for (index, column) in table.columns.iter().enumerate() {
            if let Some(proportion) = column.width {
                // Pandoc's default reStructuredText line width is 72 columns;
                // three columns of that allocation are consumed by grid-cell borders/padding.
                widths[index] = widths[index].max(proportional_column_width(
                    proportion,
                    spanned_columns[index],
                ));
            }
        }
    }
    if !table.caption.long.is_empty() || table.caption.short.is_some() {
        for width in &mut widths {
            *width = (*width).max(5);
        }
    }
    let mut pad = " ".repeat(indent);
    if !table.caption.long.is_empty() || table.caption.short.is_some() {
        let caption = table
            .caption
            .short
            .as_deref()
            .map(inline_text)
            .unwrap_or_else(|| {
                table
                    .caption
                    .long
                    .iter()
                    .map(block_text)
                    .collect::<Vec<_>>()
                    .join(" ")
            });
        out.push_str(&format!("{}.. table:: {}\n\n", pad, caption));
        pad.push_str("   ");
    }
    if grid {
        let border = |marker: char, spans: Option<&[usize]>| {
            let mut line = String::new();
            let mut column = 0;
            let mut cell_index = 0;
            while column < columns {
                if column > 0 {
                    line.push('+');
                }
                let span = spans.map(|spans| spans[cell_index]).unwrap_or(1);
                let segment_width =
                    widths[column..column + span].iter().sum::<usize>() + 3 * span - 1;
                line.push(marker);
                line.push_str(&marker.to_string().repeat(segment_width - 2));
                line.push(marker);
                column += span;
                cell_index += 1;
            }
            format!("{}+{}+", pad, line)
        };
        let first_row_spans = rows.first().map(|row| {
            row.cells
                .iter()
                .map(|cell| cell.column_span as usize)
                .collect::<Vec<_>>()
        });
        out.push_str(&border('-', first_row_spans.as_deref()));
        out.push('\n');
        for (row_index, row) in values.iter().enumerate() {
            let height = row.iter().map(Vec::len).max().unwrap_or(1);
            for line_index in 0..height {
                out.push_str(&pad);
                let mut column = 0;
                for (cell_index, cell) in row.iter().enumerate() {
                    let span = rows[row_index].cells[cell_index].column_span as usize;
                    let cell_width =
                        widths[column..column + span].iter().sum::<usize>() + 3 * (span - 1);
                    let value = cell.get(line_index).map(String::as_str).unwrap_or("");
                    out.push_str("| ");
                    out.push_str(value);
                    out.push_str(&" ".repeat(cell_width.saturating_sub(value.width()) + 1));
                    column += span;
                }
                out.push('|');
                out.push('\n');
            }
            let marker = if row_index + 1 == table.head.rows.len() {
                '='
            } else {
                '-'
            };
            out.push_str(&border(marker, None));
            out.push('\n');
        }
        if rows.is_empty() {
            out.push_str(&border('-', None));
        }
    } else {
        let separator = || {
            widths
                .iter()
                .map(|width| "=".repeat(*width))
                .collect::<Vec<_>>()
                .join(" ")
        };
        out.push_str(&pad);
        out.push_str(&separator());
        out.push('\n');
        for (row_index, row) in values.iter().enumerate() {
            out.push_str(&pad);
            for (column, width) in widths.iter().enumerate() {
                if column > 0 {
                    out.push(' ');
                }
                let value = row
                    .get(column)
                    .and_then(|cell| cell.first())
                    .map(String::as_str)
                    .unwrap_or("");
                let spare = width.saturating_sub(value.width());
                out.push_str(value);
                if column + 1 < columns {
                    out.push_str(&" ".repeat(spare));
                }
            }
            out.push('\n');
            if row_index + 1 == table.head.rows.len() {
                out.push_str(&pad);
                out.push_str(&separator());
                out.push('\n');
            }
        }
        out.push_str(&pad);
        out.push_str(&separator());
    }
}

fn cell_lines(cell: &folio_core::model::Cell) -> Vec<String> {
    let mut lines = vec![String::new()];
    for (block_index, block) in cell.blocks.iter().enumerate() {
        if block_index > 0 {
            lines.push(String::new());
        }
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                for inline in inlines {
                    if matches!(inline, Inline::SoftBreak | Inline::LineBreak) {
                        lines.push(String::new());
                    } else {
                        render_inlines(
                            std::slice::from_ref(inline),
                            lines.last_mut().unwrap(),
                            &mut State::default(),
                        );
                    }
                }
            }
            Block::CodeBlock(_, code) => {
                if lines.last().is_some_and(|line| !line.is_empty()) {
                    lines.push("::".to_owned());
                } else {
                    *lines.last_mut().unwrap() = "::".to_owned();
                }
                lines.push(String::new());
                lines.extend(code.lines().map(|line| format!("   {line}")));
                if code.is_empty() {
                    lines.push("   ".to_owned());
                }
            }
            other => {
                let text = block_text(other);
                lines.last_mut().unwrap().push_str(&text);
            }
        }
    }
    lines
}

fn render_list(
    items: &[Vec<Block>],
    _ordered: bool,
    out: &mut String,
    indent: usize,
    state: &mut State,
) {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&" ".repeat(indent));
        out.push_str("- ");
        if let Some((first, rest)) = item.split_first() {
            render_list_item_block(first, out, indent + 2, state);
            for block in rest {
                out.push_str("\n\n");
                if matches!(block, Block::Plain(_) | Block::Para(_)) {
                    out.push_str(&" ".repeat(indent + 2));
                }
                render_list_item_block(block, out, indent + 2, state);
            }
        }
    }
}
fn render_ordered(
    attrs: &folio_core::model::ListAttributes,
    items: &[Vec<Block>],
    out: &mut String,
    indent: usize,
    state: &mut State,
) {
    for (idx, item) in items.iter().enumerate() {
        let n = attrs.start + idx as i64;
        let marker = match (attrs.style, attrs.delimiter) {
            (ListNumberStyle::LowerAlpha, _) => {
                format!("{}.", char::from(b'a' + ((n - 1) as u8 % 26)))
            }
            (ListNumberStyle::UpperAlpha, _) => {
                format!("{}.", char::from(b'A' + ((n - 1) as u8 % 26)))
            }
            (ListNumberStyle::LowerRoman, _) => format!("{}. ", roman(n)),
            (ListNumberStyle::UpperRoman, _) => format!("{}. ", roman(n).to_uppercase()),
            (ListNumberStyle::Example, _) => "#.".to_owned(),
            (_, ListNumberDelimiter::OneParen) => format!("{})", n),
            (_, ListNumberDelimiter::TwoParens) => format!("({})", n),
            _ => format!("{}.", n),
        };
        out.push_str(&" ".repeat(indent));
        out.push_str(&marker);
        out.push(' ');
        if let Some((first, rest)) = item.split_first() {
            render_list_item_block(first, out, indent + marker.width() + 1, state);
            for block in rest {
                let continuation = indent + marker.width() + 1;
                out.push_str("\n\n");
                if matches!(block, Block::Plain(_) | Block::Para(_)) {
                    out.push_str(&" ".repeat(continuation));
                }
                render_list_item_block(block, out, continuation, state);
            }
        }
    }
}
fn render_list_item_block(block: &Block, out: &mut String, indent: usize, state: &mut State) {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => render_inlines(inlines, out, state),
        other => render_blocks(std::slice::from_ref(other), out, indent, state),
    }
}
fn roman(mut value: i64) -> String {
    let mut out = String::new();
    for (n, s) in [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ] {
        while value >= n {
            out.push_str(s);
            value -= n;
        }
    }
    out
}

fn render_inlines(inlines: &[Inline], out: &mut String, state: &mut State) {
    let mut last_significant_was_link = false;
    for inline in inlines {
        match inline {
            Inline::Str(s) => out.push_str(&escape(s)),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push(' '),
            Inline::LineBreak => out.push_str("\\\n"),
            Inline::Emph(xs) => wrapped(xs, out, state, "*"),
            Inline::Strong(xs) => wrapped(xs, out, state, "**"),
            Inline::Strikeout(xs) => wrapped(xs, out, state, "``"),
            Inline::Underline(xs) | Inline::SmallCaps(xs) | Inline::Span(_, xs) => {
                render_inlines(xs, out, state)
            }
            Inline::Superscript(xs) => {
                out.push_str(":sup:`");
                render_inlines(xs, out, state);
                out.push('`');
            }
            Inline::Subscript(xs) => {
                out.push_str(":sub:`");
                render_inlines(xs, out, state);
                out.push('`');
            }
            Inline::Quoted(_, xs) => {
                out.push('“');
                render_inlines(xs, out, state);
                out.push('”');
            }
            Inline::Code(_, s) => {
                out.push_str("``");
                out.push_str(s);
                out.push_str("``");
            }
            Inline::Math(_, s) => {
                out.push_str(":math:`");
                out.push_str(s);
                out.push('`');
            }
            Inline::RawInline(_, _) => (),
            Inline::Link(_attr, xs, target) => {
                if last_significant_was_link && out.ends_with(' ') {
                    out.pop();
                    out.push('\n');
                }
                out.push('`');
                render_inlines(xs, out, state);
                out.push_str(&format!(" <{}>`__", target.url));
            }
            Inline::Image(attr, xs, target) => {
                let alt = inline_text(xs);
                let name = if !attr.identifier.is_empty() {
                    alt.clone()
                } else {
                    format!("image-{}", state.substitutions.len() + 1)
                };
                out.push_str(&format!("|{}|", name));
                state.substitutions.insert(
                    name,
                    format!("image:: {}\n   :name: {}", target.url, attr.identifier),
                );
            }
            Inline::Note(blocks) => {
                let note = blocks.iter().map(block_text).collect::<Vec<_>>().join(" ");
                let index = state.notes.len() + 1;
                state.notes.push(note);
                out.push_str(&format!(" [{}]_", index));
            }
            Inline::Cite(_, xs) => render_inlines(xs, out, state),
        }
        if !matches!(inline, Inline::Space | Inline::SoftBreak) {
            last_significant_was_link = matches!(inline, Inline::Link(_, _, _));
        }
    }
}
fn wrapped(xs: &[Inline], out: &mut String, state: &mut State, marker: &str) {
    out.push_str(marker);
    render_inlines(xs, out, state);
    out.push_str(marker);
}
fn inline_text(xs: &[Inline]) -> String {
    let mut out = String::new();
    let mut state = State::default();
    render_inlines(xs, &mut out, &mut state);
    out
}
fn block_text(block: &Block) -> String {
    match block {
        Block::Plain(xs) | Block::Para(xs) => inline_text(xs),
        _ => String::new(),
    }
}
fn meta_text(meta: &MetaValue) -> String {
    match meta {
        MetaValue::String(s) => s.clone(),
        MetaValue::Inlines(xs) => inline_text(xs),
        MetaValue::List(xs) => xs.iter().map(meta_text).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    }
}
fn escape(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if "\\`*_|".contains(ch) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}
