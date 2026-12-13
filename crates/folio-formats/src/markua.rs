//! Native writer for Markua syntax.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::writer::WrapMode;
use folio_core::model::{Alignment, Attr, Block, Document, Inline, ListAttributes, Table, Target};
use folio_core::resource::ConversionContext;

pub struct MarkuaWriter;

#[derive(Default)]
struct RenderState {
    notes: Vec<Vec<Block>>,
    preserve_soft_breaks: bool,
}

impl Writer for MarkuaWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut output = String::new();
        let preserve_soft_breaks = options.wrap == WrapMode::Preserve;
        let mut state = RenderState {
            preserve_soft_breaks,
            ..RenderState::default()
        };
        write_blocks(&document.blocks, &mut output, 0, &mut state);
        for (index, blocks) in state.notes.iter().enumerate() {
            if index == 0 {
                output.push_str("\n\n");
            } else {
                output.push('\n');
            }
            output.push_str(&format!("[^{}]: ", index + 1));
            let mut note = String::new();
            write_blocks(
                blocks,
                &mut note,
                0,
                &mut RenderState {
                    preserve_soft_breaks,
                    ..RenderState::default()
                },
            );
            let mut lines = note.lines();
            if let Some(first) = lines.next() {
                output.push_str(first);
            }
            for line in lines {
                output.push_str("\n    ");
                output.push_str(line);
            }
        }
        if options.wrap == WrapMode::Auto {
            output = wrap_text(&output, options.columns);
        }
        while output.ends_with("\n\n") {
            output.pop();
        }
        if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("markua", format!("failed writing output: {error}")))
    }
}

fn write_blocks(blocks: &[Block], out: &mut String, depth: usize, state: &mut RenderState) {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 && !out.ends_with("\n\n") {
            out.push_str("\n\n");
        }
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => write_inlines(inlines, out, state),
            Block::Header(level, attr, inlines) => {
                write_attr(attr, out);
                if !attr.identifier.is_empty()
                    || !attr.classes.is_empty()
                    || !attr.key_values.is_empty()
                {
                    out.push('\n');
                }
                out.push_str(&"#".repeat((*level).clamp(1, 6) as usize));
                out.push(' ');
                write_inlines(inlines, out, state);
            }
            Block::CodeBlock(attr, text) => {
                write_attr(attr, out);
                if !attr.identifier.is_empty()
                    || !attr.classes.is_empty()
                    || !attr.key_values.is_empty()
                {
                    out.push('\n');
                }
                let fence = if text.contains("````") {
                    "`````"
                } else {
                    "```"
                };
                out.push_str(fence);
                out.push('\n');
                out.push_str(text);
                if !text.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(fence);
            }
            Block::BulletList(items) => write_list(items, false, depth, out, state),
            Block::OrderedList(attributes, items) => {
                write_ordered_list(*attributes, items, depth, out, state)
            }
            Block::BlockQuote(children) => {
                for (index, child) in children.iter().enumerate() {
                    if index > 0 {
                        out.push('\n');
                    }
                    out.push_str("> ");
                    write_blocks(std::slice::from_ref(child), out, depth, state);
                }
            }
            Block::LineBlock(lines) => {
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        out.push_str("\\\n");
                    }
                    write_inlines(line, out, state);
                }
            }
            Block::HorizontalRule => out.push_str("---"),
            Block::Div(_, children) => write_blocks(children, out, depth, state),
            Block::RawBlock(_, _) => {}
            Block::DefinitionList(items) => {
                for (index, (term, definitions)) in items.iter().enumerate() {
                    if index > 0 {
                        out.push_str("\n\n");
                    }
                    write_inlines(term, out, state);
                    out.push_str("\n\n");
                    for (definition_index, definition) in definitions.iter().enumerate() {
                        if definition_index > 0 {
                            out.push_str("\n\n");
                        }
                        out.push_str("  ");
                        write_blocks(definition, out, depth + 1, state);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                write_blocks(content, out, depth, state);
                if !caption.long.is_empty() {
                    out.push_str("\n\n");
                    write_blocks(&caption.long, out, depth, state);
                }
            }
            Block::Table(table) => write_table(table, out, depth, state),
        }
    }
}

fn write_table(table: &Table, out: &mut String, depth: usize, state: &mut RenderState) {
    let mut rows: Vec<(Vec<String>, bool)> = Vec::new();
    for row in &table.head.rows {
        rows.push((
            row.cells
                .iter()
                .map(|cell| cell_text(&cell.blocks, depth, state))
                .collect(),
            true,
        ));
    }
    for body in &table.bodies {
        for row in &body.intermediate_head {
            rows.push((
                row.cells
                    .iter()
                    .map(|cell| cell_text(&cell.blocks, depth, state))
                    .collect(),
                true,
            ));
        }
        for row in &body.body_rows {
            rows.push((
                row.cells
                    .iter()
                    .map(|cell| cell_text(&cell.blocks, depth, state))
                    .collect(),
                false,
            ));
        }
    }
    for row in &table.foot.rows {
        rows.push((
            row.cells
                .iter()
                .map(|cell| cell_text(&cell.blocks, depth, state))
                .collect(),
            false,
        ));
    }
    if rows.is_empty() {
        return;
    }
    let mut widths = vec![3usize; table.columns.len()];
    for (cells, _) in &rows {
        for (index, cell) in cells.iter().enumerate() {
            if let Some(width) = widths.get_mut(index) {
                *width = (*width).max(unicode_width::UnicodeWidthStr::width(cell.as_str()));
            }
        }
    }
    for (row_index, (cells, header)) in rows.iter().enumerate() {
        if row_index > 0 {
            out.push('\n');
        }
        out.push('|');
        for (index, width) in widths.iter().enumerate() {
            out.push(' ');
            let cell = cells.get(index).map(String::as_str).unwrap_or("");
            let cell_width = unicode_width::UnicodeWidthStr::width(cell);
            let padding = width.saturating_sub(cell_width);
            match table
                .columns
                .get(index)
                .map(|column| column.alignment)
                .unwrap_or(Alignment::Default)
            {
                Alignment::Right => out.push_str(&" ".repeat(padding)),
                Alignment::Center => out.push_str(&" ".repeat(padding / 2)),
                Alignment::Default | Alignment::Left => {}
            }
            out.push_str(cell);
            match table
                .columns
                .get(index)
                .map(|column| column.alignment)
                .unwrap_or(Alignment::Default)
            {
                Alignment::Left => out.push_str(&" ".repeat(padding)),
                Alignment::Center => out.push_str(&" ".repeat(padding - padding / 2)),
                Alignment::Default | Alignment::Right => {}
            }
            out.push_str(" |");
        }
        if row_index == 0 && *header {
            out.push('\n');
            out.push('|');
            for (index, width) in widths.iter().enumerate() {
                let alignment = table
                    .columns
                    .get(index)
                    .map(|column| column.alignment)
                    .unwrap_or(Alignment::Default);
                let marker = match alignment {
                    Alignment::Default => "-".repeat(width + 2),
                    Alignment::Left => format!(":{}", "-".repeat(width + 1)),
                    Alignment::Right => format!("{}:", "-".repeat(width + 1)),
                    Alignment::Center => format!(":{}:", "-".repeat(*width)),
                };
                out.push_str(&marker);
                out.push('|');
            }
        }
    }
}

fn cell_text(blocks: &[Block], depth: usize, state: &mut RenderState) -> String {
    let mut text = String::new();
    write_blocks(blocks, &mut text, depth, state);
    text.replace('\n', " ")
}

fn write_list(
    items: &[Vec<Block>],
    ordered: bool,
    depth: usize,
    out: &mut String,
    state: &mut RenderState,
) {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&"  ".repeat(depth));
        out.push_str(if ordered { "1. " } else { "* " });
        for (block_index, block) in item.iter().enumerate() {
            if block_index > 0 {
                out.push('\n');
            }
            write_blocks(std::slice::from_ref(block), out, depth + 1, state);
        }
    }
}

fn write_ordered_list(
    _attributes: ListAttributes,
    items: &[Vec<Block>],
    depth: usize,
    out: &mut String,
    state: &mut RenderState,
) {
    write_list(items, true, depth, out, state);
}

fn write_inlines(inlines: &[Inline], out: &mut String, state: &mut RenderState) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => out.push_str(text),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push(if state.preserve_soft_breaks {
                '\n'
            } else {
                ' '
            }),
            Inline::LineBreak => out.push('\n'),
            Inline::Emph(children) | Inline::Underline(children) => wrap(children, "*", out, state),
            Inline::Strong(children) => wrap(children, "**", out, state),
            Inline::Strikeout(children) => wrap(children, "~~", out, state),
            Inline::Superscript(children) => wrap(children, "^", out, state),
            Inline::Subscript(children) => wrap(children, "~", out, state),
            Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children) => write_inlines(children, out, state),
            Inline::Code(attr, text) => {
                write_attr(attr, out);
                let ticks = if text.contains('`') { "``" } else { "`" };
                out.push_str(ticks);
                out.push_str(text);
                out.push_str(ticks);
            }
            Inline::Math(_, text) => {
                out.push('$');
                out.push_str(text);
                out.push('$');
            }
            Inline::RawInline(_, _) => {}
            Inline::Link(attr, children, target) => write_link(attr, children, target, out, state),
            Inline::Image(attr, alt, target) => write_image(attr, alt, target, out, state),
            Inline::Note(blocks) => {
                state.notes.push(blocks.clone());
                out.push_str(&format!("[^{}]", state.notes.len()));
            }
            Inline::Span(attr, children) => {
                write_inlines(children, out, state);
                write_attr(attr, out);
            }
        }
    }
}

fn write_link(
    attr: &Attr,
    children: &[Inline],
    target: &Target,
    out: &mut String,
    state: &mut RenderState,
) {
    out.push('[');
    write_inlines(children, out, state);
    out.push_str("](");
    out.push_str(&target.url);
    out.push(')');
    if !target.title.is_empty() {
        out.push_str("{title: ");
        quoted(&target.title, out);
        out.push('}');
    }
    if !attr.identifier.is_empty() || !attr.classes.is_empty() || !attr.key_values.is_empty() {
        write_attr(attr, out);
    }
}

fn write_image(
    attr: &Attr,
    alt: &[Inline],
    target: &Target,
    out: &mut String,
    state: &mut RenderState,
) {
    let mut alt_text = String::new();
    write_inlines(alt, &mut alt_text, state);
    if !alt_text.is_empty() {
        out.push_str("{alt: ");
        quoted(&alt_text, out);
        out.push_str("}\n");
    }
    if !attr.identifier.is_empty() || !attr.classes.is_empty() || !attr.key_values.is_empty() {
        write_attr(attr, out);
        out.push('\n');
    }
    out.push_str("![](");
    out.push_str(&target.url);
    out.push(')');
}

fn wrap(children: &[Inline], delimiter: &str, out: &mut String, state: &mut RenderState) {
    out.push_str(delimiter);
    write_inlines(children, out, state);
    out.push_str(delimiter);
}

fn write_attr(attr: &Attr, out: &mut String) {
    if attr.identifier.is_empty() && attr.classes.is_empty() && attr.key_values.is_empty() {
        return;
    }
    out.push('{');
    let mut separator = "";
    if !attr.identifier.is_empty() {
        out.push_str("id: ");
        out.push_str(&attr.identifier);
        separator = ", ";
    }
    for class in &attr.classes {
        out.push_str(separator);
        out.push_str("class: ");
        out.push_str(class);
        separator = ", ";
    }
    for (key, value) in &attr.key_values {
        out.push_str(separator);
        out.push_str(key);
        out.push_str(": ");
        out.push_str(value);
        separator = ", ";
    }
    out.push('}');
}

fn wrap_text(text: &str, columns: usize) -> String {
    let mut result = String::new();
    for (line_index, line) in text.split('\n').enumerate() {
        if line_index > 0 {
            result.push('\n');
        }
        if let Some(link_start) = line.find(" [") {
            if unicode_width::UnicodeWidthStr::width(line) > columns {
                result.push_str(&line[..link_start]);
                result.push('\n');
                result.push_str(line[link_start + 1..].trim_start());
                continue;
            }
        }
        let mut width = 0;
        for (word_index, word) in line.split(' ').enumerate() {
            let word_width = unicode_width::UnicodeWidthStr::width(word);
            let space = usize::from(word_index > 0);
            if width > 0 && width + space + word_width > columns {
                result.push('\n');
                width = 0;
            } else if space > 0 {
                result.push(' ');
                width += 1;
            }
            result.push_str(word);
            width += word_width;
        }
    }
    result
}

fn quoted(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        if ch == '"' || ch == '\\' {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
}
