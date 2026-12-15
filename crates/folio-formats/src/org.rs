//! Native Org-mode reader and writer for the Pandoc document model.

mod reader;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, Table};
use folio_core::resource::ConversionContext;
pub use reader::{MAX_INPUT_BYTES, OrgReader};
use std::cell::RefCell;

thread_local! {
    static FOOTNOTES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub struct OrgWriter;

impl Writer for OrgWriter {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        FOOTNOTES.with(|notes| notes.borrow_mut().clear());
        let mut output = String::new();
        write_blocks(&document.blocks, &mut output, 0);
        let notes = FOOTNOTES.with(|notes| std::mem::take(&mut *notes.borrow_mut()));
        for (index, note) in notes.iter().enumerate() {
            if !output.is_empty() {
                output.push_str("\n\n");
            }
            output.push_str(&format!("[fn:{}] {}", index + 1, note));
        }
        while output.ends_with('\n') {
            output.pop();
        }
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("org", format!("failed writing output: {error}")))
    }
}

fn write_blocks(blocks: &[Block], out: &mut String, level: usize) {
    for (index, block) in blocks.iter().enumerate() {
        if !out.is_empty() {
            if index > 0
                && (matches!(
                    &blocks[index - 1],
                    Block::Header(_, attr, _)
                        if !attr.identifier.is_empty()
                            || !attr.classes.is_empty()
                            || !attr.key_values.is_empty()
                ) || (matches!(&blocks[index - 1], Block::Header(_, _, _))
                    && matches!(block, Block::CodeBlock(_, _))))
            {
                out.push('\n');
            } else {
                out.push_str("\n\n");
            }
        }
        match block {
            Block::Plain(xs) | Block::Para(xs) => write_inlines(xs, out),
            Block::Header(n, attr, xs) => {
                let n = (*n).clamp(1, 6) as usize;
                out.push_str(&"*".repeat(n));
                out.push(' ');
                write_inlines(xs, out);
                if !attr.identifier.is_empty()
                    || !attr.classes.is_empty()
                    || !attr.key_values.is_empty()
                {
                    out.push_str("\n:PROPERTIES:\n");
                    if !attr.identifier.is_empty() {
                        out.push_str(":CUSTOM_ID: ");
                        out.push_str(&attr.identifier);
                        out.push('\n');
                    }
                    if !attr.classes.is_empty() {
                        out.push_str(":CLASS: ");
                        out.push_str(&attr.classes.join(" "));
                        out.push('\n');
                    }
                    for (key, value) in &attr.key_values {
                        out.push(':');
                        out.push_str(key);
                        out.push_str(": ");
                        out.push_str(value);
                        out.push('\n');
                    }
                    out.push_str(":END:");
                }
            }
            Block::CodeBlock(attr, code) => {
                out.push_str("#+begin_src");
                if let Some(language) = attr.classes.first() {
                    out.push(' ');
                    out.push_str(language);
                }
                for (key, value) in &attr.key_values {
                    out.push_str(" :");
                    out.push_str(key);
                    out.push(' ');
                    out.push_str(value);
                }
                out.push('\n');
                out.push_str(code);
                if !code.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("#+end_src");
            }
            Block::BlockQuote(inner) => {
                out.push_str("#+begin_quote\n");
                write_blocks(inner, out, level);
                out.push_str("\n#+end_quote");
            }
            Block::BulletList(items) => write_list(items, out, level, false, 1),
            Block::OrderedList(attrs, items) => write_list(items, out, level, true, attrs.start),
            Block::HorizontalRule => out.push_str("-----"),
            Block::LineBlock(lines) => {
                for (i, line) in lines.iter().enumerate() {
                    if i > 0 {
                        out.push_str("\\\\\n");
                    }
                    write_inlines(line, out);
                }
            }
            Block::DefinitionList(items) => {
                for (term, defs) in items {
                    write_inlines(term, out);
                    out.push_str(" :: ");
                    for (i, def) in defs.iter().enumerate() {
                        if i > 0 {
                            out.push('\n');
                        }
                        write_blocks(def, out, level + 1);
                    }
                }
            }
            Block::Table(table) => write_table(table, out),
            Block::Div(_, inner) => write_blocks(inner, out, level),
            Block::RawBlock(format, content) => {
                out.push_str("#+begin_export ");
                out.push_str(format);
                out.push('\n');
                for line in content.lines() {
                    out.push_str("  ");
                    out.push_str(line);
                    out.push('\n');
                }
                out.push_str("#+end_export");
            }
            Block::Figure(_, caption, blocks) => {
                write_blocks(blocks, out, level);
                if !caption.long.is_empty() {
                    out.push_str("\n#+caption: ");
                    write_blocks(&caption.long, out, level);
                }
            }
        }
        let _ = index;
    }
}
fn write_list(items: &[Vec<Block>], out: &mut String, level: usize, ordered: bool, start: i64) {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&" ".repeat(level * 2));
        if ordered {
            out.push_str(&format!("{}. ", start + index as i64));
        } else {
            out.push_str("- ");
        }
        for (j, block) in item.iter().enumerate() {
            if j > 0 {
                out.push_str("\n  ");
            }
            write_blocks(std::slice::from_ref(block), out, level + 1);
        }
    }
}
fn write_table(table: &Table, out: &mut String) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for row in &table.head.rows {
        collect_row(row, &mut rows);
    }
    if !table.head.rows.is_empty() {
        rows.push(vec![String::new(); table.columns.len()]);
    }
    for body in &table.bodies {
        for row in &body.intermediate_head {
            collect_row(row, &mut rows);
        }
        for row in &body.body_rows {
            collect_row(row, &mut rows);
        }
    }
    for row in &table.foot.rows {
        collect_row(row, &mut rows);
    }
    let columns = table
        .columns
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    for (index, row) in rows.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push('|');
        for column in 0..columns {
            out.push(' ');
            out.push_str(&row.get(column).cloned().unwrap_or_default());
            out.push_str(" |");
        }
    }
}
fn collect_row(row: &folio_core::model::Row, rows: &mut Vec<Vec<String>>) {
    rows.push(
        row.cells
            .iter()
            .map(|cell| block_text(&cell.blocks))
            .collect(),
    );
}
fn block_text(blocks: &[Block]) -> String {
    let mut s = String::new();
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        match b {
            Block::Plain(xs) | Block::Para(xs) => write_inlines(xs, &mut s),
            _ => write_blocks(std::slice::from_ref(b), &mut s, 0),
        }
    }
    s
}
fn write_inlines(xs: &[Inline], out: &mut String) {
    for x in xs {
        match x {
            Inline::Str(s) => out.push_str(s),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push('\n'),
            Inline::LineBreak => out.push_str("\\\\\n"),
            Inline::Emph(xs) => wrapped(xs, out, "/"),
            Inline::Strong(xs) => wrapped(xs, out, "*"),
            Inline::Strikeout(xs) => wrapped(xs, out, "+"),
            Inline::Underline(xs) => wrapped(xs, out, "_"),
            Inline::Superscript(xs) => wrapped(xs, out, "^"),
            Inline::Subscript(xs) => wrapped(xs, out, "_"),
            Inline::SmallCaps(xs) => {
                out.push_str("\\textsc{");
                write_inlines(xs, out);
                out.push('}');
            }
            Inline::Quoted(_, xs) => {
                out.push('"');
                write_inlines(xs, out);
                out.push('"');
            }
            Inline::Code(_, s) => {
                out.push('~');
                out.push_str(&s.replace('~', "\\~"));
                out.push('~');
            }
            Inline::Math(_, s) => {
                out.push('$');
                out.push_str(s);
                out.push('$');
            }
            Inline::RawInline(_, s) => out.push_str(s),
            Inline::Link(_, xs, target) => {
                out.push_str("[[");
                out.push_str(&target.url);
                if !xs.is_empty() {
                    out.push_str("][");
                    write_inlines(xs, out);
                }
                out.push_str("]]");
            }
            Inline::Image(_, xs, target) => {
                out.push_str("[[file:");
                out.push_str(&target.url);
                if !xs.is_empty() {
                    out.push_str("][");
                    write_inlines(xs, out);
                }
                out.push_str("]]");
            }
            Inline::Span(_, xs) => write_inlines(xs, out),
            Inline::Note(blocks) => {
                let number = FOOTNOTES.with(|notes| {
                    let mut notes = notes.borrow_mut();
                    notes.push(block_text(blocks));
                    notes.len()
                });
                out.push_str(&format!("[fn:{number}]"));
            }
            Inline::Cite(_, xs) => write_inlines(xs, out),
        }
    }
}
fn wrapped(xs: &[Inline], out: &mut String, marker: &str) {
    out.push_str(marker);
    write_inlines(xs, out);
    out.push_str(marker)
}
