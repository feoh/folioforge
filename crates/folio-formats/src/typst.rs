//! Native, non-evaluating Typst readers and writers for the modeled document tree.
mod reader;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Block, Caption, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle,
    MathType, Table,
};
use folio_core::resource::ConversionContext;
pub use reader::TypstReader;

pub struct TypstWriter;

impl Writer for TypstWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if options.standalone {
            return Err(FormatError::new(
                "typst",
                "standalone output is unsupported",
            ));
        }
        let mut output = String::new();
        blocks(&document.blocks, &mut output);
        if output.contains(NOTE_UNSUPPORTED) {
            return Err(FormatError::new(
                "typst",
                "notes must contain exactly one plain-text paragraph",
            ));
        }
        if output.contains(TABLE_UNSUPPORTED) {
            return Err(FormatError::new(
                "typst",
                "table shape requires unsupported attributes, widths, row spans, cell alignments, or multiple footer rows",
            ));
        }
        if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("typst", format!("failed writing output: {error}")))
    }
}

fn blocks(items: &[Block], out: &mut String) {
    let mut emitted = false;
    let mut previous_was_header = false;
    for block in items {
        if matches!(block, Block::RawBlock(_, _)) {
            continue;
        }
        if emitted && !out.ends_with("\n\n") {
            out.push_str(if previous_was_header { "\n" } else { "\n\n" });
        }
        let before = out.len();
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => inlines_write(inlines, out),
            Block::Header(level, attr, inlines) => {
                out.push_str(&"=".repeat((*level).clamp(1, 6) as usize));
                out.push(' ');
                inlines_write(inlines, out);
                if !attr.identifier.is_empty() {
                    out.push_str(" <");
                    label_escape(&attr.identifier, out);
                    out.push('>');
                }
            }
            Block::CodeBlock(_, text) => {
                let fence = code_fence(text, 3);
                out.push_str(&fence);
                out.push('\n');
                out.push_str(text);
                if !text.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&fence);
            }
            // Raw source is not forwarded: it could introduce file or network reads
            // when the resulting document is later compiled.
            Block::RawBlock(_, _) => {}
            Block::HorizontalRule => out.push_str("#divider()"),
            Block::BlockQuote(children) => {
                out.push_str("#quote(block: true)[\n");
                blocks(children, out);
                out.push_str("\n]");
            }
            Block::Div(_, children) => blocks(children, out),
            Block::BulletList(items) => list(items, None, out),
            Block::OrderedList(attributes, items) => list(items, Some(*attributes), out),
            Block::LineBlock(lines) => {
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        out.push_str(" \\ ");
                    }
                    inlines_write(line, out);
                }
            }
            Block::DefinitionList(items) => {
                for (index, (term, definitions)) in items.iter().enumerate() {
                    if index > 0 {
                        out.push_str("\n\n");
                    }
                    out.push_str("/ ");
                    inlines_write(term, out);
                    out.push_str(": ");
                    if let [definition] = definitions.as_slice()
                        && matches!(definition.as_slice(), [Block::Plain(_) | Block::Para(_)])
                    {
                        blocks(definition, out);
                    } else {
                        out.push_str("#block[\n");
                        for (definition_index, definition) in definitions.iter().enumerate() {
                            if definition_index > 0 {
                                out.push_str("\n\n");
                            }
                            blocks(definition, out);
                        }
                        out.push_str("\n]");
                    }
                }
            }
            Block::Figure(attr, figure_caption, content) => {
                out.push_str("#figure([");
                blocks(content, out);
                out.push_str("\n\n  ],\n  caption: [\n    ");
                caption(figure_caption, out);
                out.push_str("\n  ]\n)");
                if !attr.identifier.is_empty() {
                    out.push('\n');
                    out.push('<');
                    label_escape(&attr.identifier, out);
                    out.push('>');
                }
            }
            Block::Table(table) => table_write(table, out),
        }
        if out.len() > before {
            emitted = true;
            previous_was_header = matches!(block, Block::Header(..));
        }
    }
}

fn code_fence(text: &str, minimum: usize) -> String {
    let longest_run = text
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    "`".repeat(minimum.max(longest_run + 1))
}

fn list(items: &[Vec<Block>], ordered: Option<ListAttributes>, out: &mut String) {
    let simple_items = items
        .iter()
        .map(|item| match item.as_slice() {
            [Block::Plain(inlines)] | [Block::Para(inlines)] => Some(inlines.as_slice()),
            _ => None,
        })
        .collect::<Option<Vec<_>>>();
    if let Some(simple_items) = simple_items.filter(|_| !items.is_empty()) {
        if let Some(attributes) = ordered {
            let numbering = list_numbering(attributes);
            let default_numbering = attributes.start == 1
                && attributes.style != ListNumberStyle::Example
                && numbering == "1.";
            if !default_numbering {
                out.push_str("#block[\n#set enum(numbering: \"");
                string_escape(&numbering, out);
                out.push_str("\", start: ");
                out.push_str(&attributes.start.to_string());
                out.push_str(")\n");
            }
            for (index, inlines) in simple_items.iter().enumerate() {
                if index > 0 {
                    out.push('\n');
                }
                out.push_str("+ ");
                inlines_write(inlines, out);
            }
            if !default_numbering {
                out.push_str("\n]");
            }
        } else {
            for (index, inlines) in simple_items.iter().enumerate() {
                if index > 0 {
                    out.push('\n');
                }
                out.push_str("- ");
                inlines_write(inlines, out);
            }
        }
        return;
    }

    if let Some(attributes) = ordered {
        out.push_str("#enum(start: ");
        out.push_str(&attributes.start.to_string());
        out.push_str(", numbering: \"");
        string_escape(&list_numbering(attributes), out);
        out.push_str("\",\n");
    } else {
        out.push_str("#list(\n");
    }
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push_str(",\n");
        }
        out.push('[');
        blocks(item, out);
        out.push(']');
    }
    out.push_str("\n)");
}

fn list_numbering(attributes: ListAttributes) -> String {
    let marker = match attributes.style {
        ListNumberStyle::DefaultStyle | ListNumberStyle::Example | ListNumberStyle::Decimal => "1",
        ListNumberStyle::LowerRoman => "i",
        ListNumberStyle::UpperRoman => "I",
        ListNumberStyle::LowerAlpha => "a",
        ListNumberStyle::UpperAlpha => "A",
    };
    match attributes.delimiter {
        ListNumberDelimiter::DefaultDelim | ListNumberDelimiter::Period => format!("{marker}."),
        ListNumberDelimiter::OneParen => format!("{marker})"),
        ListNumberDelimiter::TwoParens => format!("({marker})"),
    }
}

fn caption(value: &Caption, out: &mut String) {
    if let Some(short) = &value.short {
        inlines_write(short, out);
    } else {
        blocks(&value.long, out);
    }
}

fn table_write(table: &Table, out: &mut String) {
    if !table_shape_is_supported(table) {
        out.push_str(TABLE_UNSUPPORTED);
        return;
    }
    out.push_str("#figure(\n  align(center)[#table(\n");
    out.push_str("    columns: ");
    if table.columns.iter().all(|column| column.width.is_some()) && !table.columns.is_empty() {
        out.push('(');
        for (index, column) in table.columns.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            let percent = width_percent(column.width.expect("checked as present"))
                .expect("supported table width was validated");
            out.push_str(&format!("{percent}%"));
        }
        out.push_str("),\n");
    } else {
        out.push_str(&format!("{},\n", table.columns.len().max(1)));
    }
    out.push_str("    align: (");
    for index in 0..table.columns.len().max(1) {
        if index > 0 {
            out.push(',');
        }
        let alignment = table
            .columns
            .get(index)
            .map(|column| column.alignment)
            .unwrap_or(folio_core::model::Alignment::Default);
        out.push_str(match alignment {
            folio_core::model::Alignment::Default => "auto",
            folio_core::model::Alignment::Left => "left",
            folio_core::model::Alignment::Center => "center",
            folio_core::model::Alignment::Right => "right",
        });
    }
    out.push_str(",),\n");

    for row in &table.head.rows {
        out.push_str("    table.header(");
        write_table_cells(&row.cells, out);
        out.push_str("),\n    table.hline(),\n");
    }
    for body in &table.bodies {
        for row in &body.intermediate_head {
            out.push_str("    ");
            write_table_cells(&row.cells, out);
            out.push('\n');
        }
        if !body.intermediate_head.is_empty() {
            out.push_str("    table.hline(),\n");
        }
        for row in &body.body_rows {
            out.push_str("    ");
            write_table_cells(&row.cells, out);
            out.push('\n');
        }
    }
    if let Some(row) = table.foot.rows.first() {
        out.push_str("    table.hline(),\n    table.footer(");
        write_table_cells(&row.cells, out);
        out.push_str("),\n");
    }
    out.push_str("  )]");
    if !table.caption.long.is_empty() || table.caption.short.is_some() {
        out.push_str("\n  , caption: [");
        caption(&table.caption, out);
        if table.caption.short.is_none() && !table.caption.long.is_empty() {
            out.push_str("\n\n  ");
        }
        out.push(']');
    }
    out.push_str("\n  , kind: table\n  )");
}

fn write_table_cells(cells: &[folio_core::model::Cell], out: &mut String) {
    for (index, cell) in cells.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        if cell.column_span > 1 {
            out.push_str(&format!("table.cell(colspan: {})[", cell.column_span));
        } else {
            out.push('[');
        }
        blocks(&cell.blocks, out);
        if cell
            .blocks
            .iter()
            .any(|block| matches!(block, Block::Para(_)))
        {
            out.push_str("\n\n    ");
        }
        out.push(']');
    }
    if !cells.is_empty() {
        out.push(',');
    }
}

fn table_shape_is_supported(table: &Table) -> bool {
    let empty_attr = |attr: &folio_core::model::Attr| {
        attr.identifier.is_empty() && attr.classes.is_empty() && attr.key_values.is_empty()
    };
    let columns = table.columns.len();
    let column_alignments = column_alignments(table);
    !(!empty_attr(&table.attr)
        || !empty_attr(&table.head.attr)
        || !empty_attr(&table.foot.attr)
        || table.foot.rows.len() > 1
        || !widths_are_supported(table)
        || table.head.rows.iter().any(|row| {
            !empty_attr(&row.attr) || !cells_fit_columns(&row.cells, &column_alignments, columns)
        })
        || table.bodies.iter().any(|body| {
            !empty_attr(&body.attr)
                || body
                    .intermediate_head
                    .iter()
                    .chain(&body.body_rows)
                    .any(|row| {
                        !empty_attr(&row.attr)
                            || !cells_fit_columns(&row.cells, &column_alignments, columns)
                    })
        })
        || table.foot.rows.iter().any(|row| {
            !empty_attr(&row.attr) || !cells_fit_columns(&row.cells, &column_alignments, columns)
        }))
}

fn widths_are_supported(table: &Table) -> bool {
    let has_width = table.columns.iter().any(|column| column.width.is_some());
    if !has_width {
        return true;
    }
    if table.columns.is_empty() || table.columns.iter().any(|column| column.width.is_none()) {
        return false;
    }
    let Some(widths) = table
        .columns
        .iter()
        .map(|column| column.width.and_then(width_percent))
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    widths.iter().sum::<u32>() == 100
}

fn width_percent(width: f64) -> Option<u32> {
    if !width.is_finite() {
        return None;
    }
    let percent = width * 100.0;
    let rounded = percent.round();
    (rounded > 0.0 && rounded <= 100.0 && (percent - rounded).abs() < 1e-9)
        .then_some(rounded as u32)
}

fn column_alignments(table: &Table) -> Vec<folio_core::model::Alignment> {
    table
        .columns
        .iter()
        .map(|column| column.alignment)
        .collect()
}

fn cells_fit_columns(
    cells: &[folio_core::model::Cell],
    column_alignments: &[folio_core::model::Alignment],
    columns: usize,
) -> bool {
    let mut column = 0usize;
    for cell in cells {
        if !cell.attr.identifier.is_empty()
            || !cell.attr.classes.is_empty()
            || !cell.attr.key_values.is_empty()
            || cell.row_span != 1
            || cell.column_span < 1
        {
            return false;
        }
        let end = column.saturating_add(cell.column_span as usize);
        if end > columns {
            return false;
        }
        let covered = &column_alignments[column..end];
        if covered.iter().any(|alignment| *alignment != covered[0])
            || (cell.alignment != folio_core::model::Alignment::Default
                && covered.iter().any(|alignment| *alignment != cell.alignment))
        {
            return false;
        }
        column = end;
    }
    column == columns
}

const NOTE_UNSUPPORTED: &str = "\u{0}unsupported-typst-note\u{0}";
const TABLE_UNSUPPORTED: &str = "\u{0}unsupported-typst-table\u{0}";

fn inlines_write(items: &[Inline], out: &mut String) {
    for item in items {
        match item {
            Inline::Str(text) => text_escape(text, out),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push('\n'),
            Inline::LineBreak => out.push_str(" \\\\ "),
            Inline::Emph(xs) => wrapped("_", xs, out),
            Inline::Strong(xs) => wrapped("*", xs, out),
            Inline::Strikeout(xs) => {
                out.push_str("#strike[");
                inlines_write(xs, out);
                out.push(']');
            }
            Inline::Underline(xs) => {
                out.push_str("#underline[");
                inlines_write(xs, out);
                out.push(']');
            }
            Inline::Superscript(xs) => {
                out.push_str("#super[");
                inlines_write(xs, out);
                out.push(']');
            }
            Inline::Subscript(xs) => {
                out.push_str("#sub[");
                inlines_write(xs, out);
                out.push(']');
            }
            Inline::SmallCaps(xs) => {
                out.push_str("#smallcaps[");
                inlines_write(xs, out);
                out.push(']');
            }
            Inline::Quoted(_, xs) | Inline::Span(_, xs) | Inline::Cite(_, xs) => {
                inlines_write(xs, out)
            }
            Inline::Code(_, text) => {
                let fence = code_fence(text, 1);
                out.push_str(&fence);
                out.push_str(text);
                out.push_str(&fence);
            }
            Inline::Math(kind, text) => {
                if *kind == MathType::DisplayMath {
                    out.push_str("$ ");
                } else {
                    out.push('$');
                }
                out.push_str(text);
                if *kind == MathType::DisplayMath {
                    out.push(' ');
                }
                out.push('$');
            }
            // Raw source can contain resource-reading Typst directives; omit it.
            Inline::Link(_, label, target) => {
                out.push_str("#link(\"");
                string_escape(&target.url, out);
                out.push_str("\")[");
                inlines_write(label, out);
                out.push(']');
            }
            Inline::Image(_, alt, _) => {
                // Do not emit #image: Typst would read a local/network resource at compile time.
                out.push_str("#text[");
                inlines_write(alt, out);
                out.push(']');
            }
            Inline::Note(blocks) => {
                if let [Block::Para(note)] = blocks.as_slice()
                    && note
                        .iter()
                        .all(|inline| matches!(inline, Inline::Str(_) | Inline::Space))
                {
                    out.push_str("#footnote[");
                    inlines_write(note, out);
                    out.push(']');
                } else {
                    out.push_str(NOTE_UNSUPPORTED);
                }
            }
            Inline::RawInline(_, _) => {}
        }
    }
}

fn wrapped(mark: &str, items: &[Inline], out: &mut String) {
    out.push_str(mark);
    inlines_write(items, out);
    out.push_str(mark);
}

fn text_escape(text: &str, out: &mut String) {
    for character in text.chars() {
        if matches!(
            character,
            '#' | '$' | '*' | '_' | '[' | ']' | '@' | '<' | '>' | '\\'
        ) {
            out.push('\\');
        }
        out.push(character);
    }
}

fn label_escape(text: &str, out: &mut String) {
    for character in text.chars() {
        if matches!(character, '<' | '>' | '\\') {
            out.push('\\');
        }
        out.push(character);
    }
}

fn string_escape(text: &str, out: &mut String) {
    for character in text.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character => out.push(character),
        }
    }
}
