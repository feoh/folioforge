//! Native writer for Muse (Emacs Muse) syntax; the reader lives in
//! `muse/reader.rs` and its grammar in `muse/grammar.rs`.
mod builder;
mod grammar;
mod identifiers;
mod notes;
mod reader;

pub use reader::{MuseReader, READER_EXTENSIONS};

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Alignment, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, Table,
};
use folio_core::resource::ConversionContext;

pub struct MuseWriter;

#[derive(Default)]
struct State {
    notes: Vec<Vec<Block>>,
    amuse: bool,
}

impl Writer for MuseWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let amuse = options
            .extensions
            .iter()
            .rev()
            .find(|e| e.name == "amuse")
            .is_none_or(|e| e.enabled);
        let mut output = String::new();
        let mut state = State {
            notes: Vec::new(),
            amuse,
        };
        blocks(&document.blocks, &mut output, 0, &mut state);
        for (i, note) in state.notes.iter().enumerate() {
            output.push_str(if i == 0 { "\n\n" } else { "\n" });
            output.push_str(&format!("[{}] ", i + 1));
            let mut rendered = String::new();
            blocks(
                note,
                &mut rendered,
                0,
                &mut State {
                    notes: Vec::new(),
                    amuse,
                },
            );
            let mut lines = rendered.lines();
            if let Some(line) = lines.next() {
                output.push_str(line);
            }
            for line in lines {
                output.push('\n');
                if !line.is_empty() {
                    output.push_str("    ");
                    output.push_str(line);
                }
            }
        }
        while output.ends_with("\n\n") {
            output.pop();
        }
        if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|e| FormatError::new("muse", format!("failed writing output: {e}")))
    }
}

fn blocks(xs: &[Block], out: &mut String, depth: usize, state: &mut State) {
    for (i, block) in xs.iter().enumerate() {
        if i > 0 && !out.ends_with("\n\n") {
            out.push_str("\n\n");
        }
        match block {
            Block::Plain(ins) | Block::Para(ins) => inlines(ins, out, state),
            Block::Header(level, _, ins) => {
                let mark = "*".repeat((*level).clamp(1, 6) as usize);
                out.push_str(&mark);
                out.push(' ');
                inlines(ins, out, state);
            }
            Block::CodeBlock(_, text) => {
                out.push_str("<example>\n");
                out.push_str(text);
                if !text.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("</example>");
            }
            Block::BlockQuote(children) => {
                out.push_str("<quote>\n");
                blocks(children, out, depth + 1, state);
                out.push_str("\n</quote>");
            }
            Block::BulletList(items) => list(items, None, out, depth, state),
            Block::OrderedList(attrs, items) => list(items, Some(*attrs), out, depth, state),
            Block::Div(_, children) => blocks(children, out, depth, state),
            Block::LineBlock(lines) => {
                for (i, line) in lines.iter().enumerate() {
                    if i > 0 {
                        out.push('\n');
                    }
                    inlines(line, out, state);
                }
            }
            Block::HorizontalRule => out.push_str("----"),
            Block::RawBlock(format, text) if format == "muse" => out.push_str(text),
            Block::RawBlock(format, text)
                if format == "html" || format == "latex" || format == "tex" =>
            {
                let kind = if format == "latex" { "tex" } else { format };
                if format == "html" {
                    out.push_str("<literal style=\"html\">\n");
                    out.push_str(text);
                    out.push_str("\n</literal>");
                } else {
                    out.push_str(&format!("<literal style=\"{kind}\">"));
                    out.push_str(text);
                    out.push_str("</literal>");
                }
            }
            Block::RawBlock(_, _) => {}
            Block::DefinitionList(items) => {
                for (i, (term, defs)) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str("\n\n");
                    }
                    inlines(term, out, state);
                    for def in defs {
                        out.push_str("\n  ");
                        blocks(def, out, depth + 1, state);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                blocks(content, out, depth, state);
                if !caption.long.is_empty() {
                    out.push_str("\n\n");
                    blocks(&caption.long, out, depth, state);
                }
            }
            Block::Table(table) => render_table(table, out, state),
        }
    }
}
fn list(
    items: &[Vec<Block>],
    attrs: Option<ListAttributes>,
    out: &mut String,
    depth: usize,
    state: &mut State,
) {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&" ".repeat(depth + 1));
        if let Some(a) = attrs {
            let n = a.start + i as i64;
            if a.style == ListNumberStyle::Example {
                out.push_str(&format!("{}. ", n));
            } else if a.delimiter == ListNumberDelimiter::TwoParens {
                out.push_str(&format!("({n}) "));
            } else if a.delimiter == ListNumberDelimiter::OneParen {
                out.push_str(&format!("{n}) "));
            } else {
                out.push_str(&format!("{n}. "));
            }
        } else {
            out.push_str("* ");
        }
        if let Some((first, rest)) = item.split_first() {
            blocks(std::slice::from_ref(first), out, depth + 1, state);
            for block in rest {
                out.push_str("\n\n");
                out.push_str(&" ".repeat(depth + 3));
                blocks(std::slice::from_ref(block), out, depth + 2, state);
            }
        }
    }
}
fn render_table(t: &Table, out: &mut String, state: &mut State) {
    let mut rows = Vec::<(Vec<String>, bool)>::new();
    for r in &t.head.rows {
        rows.push((
            r.cells.iter().map(|c| cell(&c.blocks, state)).collect(),
            true,
        ));
    }
    for b in &t.bodies {
        for r in &b.intermediate_head {
            rows.push((
                r.cells.iter().map(|c| cell(&c.blocks, state)).collect(),
                true,
            ));
        }
        for r in &b.body_rows {
            rows.push((
                r.cells.iter().map(|c| cell(&c.blocks, state)).collect(),
                false,
            ));
        }
    }
    for r in &t.foot.rows {
        rows.push((
            r.cells.iter().map(|c| cell(&c.blocks, state)).collect(),
            false,
        ));
    }
    let widths: Vec<usize> = (0..rows.iter().map(|(cells, _)| cells.len()).max().unwrap_or(0))
        .map(|column| {
            rows.iter()
                .map(|(cells, _)| cells.get(column).map_or(0, String::len))
                .max()
                .unwrap_or(0)
        })
        .collect();
    for (i, (cells, header)) in rows.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push(' ');
        for (j, s) in cells.iter().enumerate() {
            if j > 0 {
                out.push_str(if *header { " || " } else { " | " });
            }
            if !header
                && t.columns
                    .get(j)
                    .is_some_and(|column| column.alignment == Alignment::Right)
            {
                out.push(' ');
            }
            out.push_str(s);
            if !header
                && !t
                    .columns
                    .get(j)
                    .is_some_and(|column| column.alignment == Alignment::Right)
            {
                out.push_str(
                    &" ".repeat(
                        widths
                            .get(j)
                            .copied()
                            .unwrap_or(s.len())
                            .saturating_sub(s.len()),
                    ),
                );
            }
        }
    }
}
fn cell(blocks_: &[Block], state: &mut State) -> String {
    let mut s = String::new();
    blocks(blocks_, &mut s, 0, state);
    s.replace('\n', " ")
}
fn inlines(xs: &[Inline], out: &mut String, state: &mut State) {
    for x in xs {
        match x {
            Inline::Str(s) => {
                for c in s.chars() {
                    if "*\\".contains(c) {
                        out.push('\\');
                    }
                    out.push(c);
                }
            }
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push(' '),
            Inline::LineBreak => out.push_str("\\\\\n"),
            Inline::Emph(v) => wrapped(v, "*", out, state),
            Inline::Strong(v) => wrapped(v, "**", out, state),
            Inline::Underline(v) => wrapped(v, if state.amuse { "_" } else { "*" }, out, state),
            Inline::Strikeout(v) => {
                out.push_str("<del>");
                inlines(v, out, state);
                out.push_str("</del>");
            }
            Inline::Superscript(v) => {
                out.push_str("<sup>");
                inlines(v, out, state);
                out.push_str("</sup>");
            }
            Inline::Subscript(v) => {
                out.push_str("<sub>");
                inlines(v, out, state);
                out.push_str("</sub>");
            }
            Inline::SmallCaps(v) => {
                out.push_str("<span style=\"font-variant:small-caps;\">");
                inlines(v, out, state);
                out.push_str("</span>");
            }
            Inline::Quoted(_, v) => {
                out.push('"');
                inlines(v, out, state);
                out.push('"');
            }
            Inline::Code(_, s) => {
                out.push('=');
                out.push_str(s);
                out.push('=');
            }
            Inline::Link(_, v, t) => {
                inlines(v, out, state);
                out.push_str("[[");
                out.push_str(&t.url);
                out.push_str("][");
                out.push_str(&t.title);
                out.push_str("]]");
            }
            Inline::Image(_, v, t) => {
                out.push_str("[[");
                out.push_str(&t.url);
                out.push_str("][");
                inlines(v, out, state);
                out.push_str("]]");
            }
            Inline::Note(note) => {
                let number = state.notes.len() + 1;
                state.notes.push(note.clone());
                out.push_str(&format!("[{number}]"));
            }
            Inline::Span(_, v) | Inline::Cite(_, v) => inlines(v, out, state),
            Inline::Math(_, s) => out.push_str(s),
            Inline::RawInline(format, s)
                if format == "html" || format == "latex" || format == "tex" =>
            {
                let kind = if format == "latex" { "tex" } else { format };
                out.push_str(&format!("<literal style=\"{kind}\">"));
                out.push_str(s);
                out.push_str("</literal>");
            }
            Inline::RawInline(_, s) => out.push_str(s),
        }
    }
}
fn wrapped(xs: &[Inline], mark: &str, out: &mut String, state: &mut State) {
    out.push_str(mark);
    inlines(xs, out, state);
    out.push_str(mark);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{BufferedOutput, ExtensionOverride};

    #[test]
    fn amuse_extension_override_selects_underline_delimiter() {
        let mut document = Document::empty();
        document
            .blocks
            .push(Block::Para(vec![Inline::Underline(vec![Inline::Str(
                "underlined".into(),
            )])]));
        let mut context = ConversionContext::new(crate::ResourceOptions {
            input_base: std::path::PathBuf::from("."),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let mut amuse = BufferedOutput::default();
        MuseWriter
            .write(
                &document,
                &FormatOptions::default(),
                &mut context,
                &mut amuse,
            )
            .unwrap();
        assert_eq!(amuse.main, b"_underlined_\n");

        let options = FormatOptions {
            extensions: vec![ExtensionOverride {
                name: "amuse".into(),
                enabled: false,
            }],
            ..FormatOptions::default()
        };
        let mut classic = BufferedOutput::default();
        MuseWriter
            .write(&document, &options, &mut context, &mut classic)
            .unwrap();
        assert_eq!(classic.main, b"*underlined*\n");
    }
}
