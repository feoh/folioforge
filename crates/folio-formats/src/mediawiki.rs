//! Native reader and writer for MediaWiki syntax.
mod dialect;
mod inlines;
mod lexicon;
mod reader;
mod table;

pub use reader::MediaWikiReader;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, MathType, QuoteType, Table};
use folio_core::resource::ConversionContext;

pub struct MediaWikiWriter;

impl Writer for MediaWikiWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut rendered_document = document.clone();
        let mut has_notes = false;
        replace_notes_in_blocks(&mut rendered_document.blocks, &mut has_notes);
        let mut output = String::new();
        write_blocks(&rendered_document.blocks, &mut output);
        while output.ends_with('\n') {
            output.pop();
        }
        if has_notes {
            separator(&mut output);
            output.push_str("<references />");
        }
        let output = options
            .template
            .render(
                document,
                &output,
                "mediawiki",
                options.standalone && options.template.template.is_some(),
                escape_text,
            )
            .map_err(|error| FormatError::new("mediawiki", error.to_string()))?;
        let mut output = output;
        if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes()).map_err(|error| {
            FormatError::new("mediawiki", format!("failed writing output: {error}"))
        })
    }
}

fn separator(out: &mut String) {
    while out.ends_with('\n') {
        out.pop();
    }
    if !out.is_empty() {
        out.push_str("\n\n");
    }
}
fn replace_notes_in_blocks(blocks: &mut [Block], has_notes: &mut bool) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                replace_notes_in_inlines(inlines, has_notes);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    replace_notes_in_inlines(line, has_notes);
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                replace_notes_in_blocks(children, has_notes);
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    replace_notes_in_blocks(item, has_notes);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    replace_notes_in_inlines(term, has_notes);
                    for definition in definitions {
                        replace_notes_in_blocks(definition, has_notes);
                    }
                }
            }
            Block::Table(table) => {
                if let Some(short) = &mut table.caption.short {
                    replace_notes_in_inlines(short, has_notes);
                }
                replace_notes_in_blocks(&mut table.caption.long, has_notes);
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head.iter_mut().chain(&mut body.body_rows)
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        replace_notes_in_blocks(&mut cell.blocks, has_notes);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                if let Some(short) = &mut caption.short {
                    replace_notes_in_inlines(short, has_notes);
                }
                replace_notes_in_blocks(&mut caption.long, has_notes);
                replace_notes_in_blocks(content, has_notes);
            }
            Block::CodeBlock(_, _) | Block::HorizontalRule | Block::RawBlock(_, _) => {}
        }
    }
}

fn replace_notes_in_inlines(inlines: &mut Vec<Inline>, has_notes: &mut bool) {
    for inline in inlines {
        match inline {
            Inline::Note(blocks) => {
                let mut note_blocks = blocks.clone();
                replace_notes_in_blocks(&mut note_blocks, has_notes);
                let mut body = String::new();
                write_blocks(&note_blocks, &mut body);
                *inline =
                    Inline::RawInline("mediawiki".into(), format!("<ref>{}</ref>", body.trim()));
                *has_notes = true;
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Cite(_, children) => replace_notes_in_inlines(children, has_notes),
            Inline::Link(_, children, _) | Inline::Image(_, children, _) => {
                replace_notes_in_inlines(children, has_notes);
            }
            Inline::Str(_)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Code(_, _)
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
}

fn write_blocks(blocks: &[Block], out: &mut String) {
    for block in blocks {
        separator(out);
        match block {
            Block::Plain(xs) | Block::Para(xs) => write_inlines(xs, out),
            Block::Header(level, _, xs) => {
                let marks = "=".repeat((*level).clamp(1, 6) as usize);
                out.push_str(&marks);
                out.push(' ');
                write_inlines(xs, out);
                out.push(' ');
                out.push_str(&marks);
            }
            Block::CodeBlock(_, code) => {
                out.push_str("<pre>");
                out.push_str(code);
                out.push_str("</pre>");
            }
            Block::BlockQuote(children) => {
                let mut nested = String::new();
                write_blocks(children, &mut nested);
                out.push_str("<blockquote>\n");
                out.push_str(&nested);
                out.push_str("\n</blockquote>");
            }
            Block::BulletList(items) => write_list(items, false, 1, out),
            Block::OrderedList(_, items) => write_list(items, true, 1, out),
            Block::LineBlock(lines) => {
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        out.push_str("<br />\n");
                    }
                    write_inlines(line, out);
                }
            }
            Block::HorizontalRule => out.push_str("----"),
            Block::Div(_, children) => write_blocks(children, out),
            Block::RawBlock(_, text) => out.push_str(text),
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    out.push(';');
                    write_inlines(term, out);
                    for definition in definitions {
                        out.push(':');
                        write_blocks(definition, out);
                    }
                }
            }
            Block::Table(table) => write_table(table, out),
            Block::Figure(_, caption, children) => {
                write_blocks(children, out);
                if !caption.long.is_empty() {
                    separator(out);
                    write_blocks(&caption.long, out);
                }
            }
        }
    }
}
fn write_list(items: &[Vec<Block>], ordered: bool, depth: usize, out: &mut String) {
    let marker = if ordered { '#' } else { '*' };
    for item in items {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&marker.to_string().repeat(depth));
        out.push(' ');
        let mut first = true;
        for block in item {
            match block {
                Block::Plain(xs) | Block::Para(xs) => {
                    if !first {
                        out.push('\n');
                    }
                    write_inlines(xs, out);
                    first = false;
                }
                Block::BulletList(children) => {
                    out.push('\n');
                    write_list(children, false, depth + 1, out);
                    first = false;
                }
                Block::OrderedList(_, children) => {
                    out.push('\n');
                    write_list(children, true, depth + 1, out);
                    first = false;
                }
                other => {
                    out.push('\n');
                    write_blocks(std::slice::from_ref(other), out);
                    first = false;
                }
            }
        }
    }
}
fn write_table(table: &Table, out: &mut String) {
    out.push_str("{| class=\"wikitable\"\n");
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
        .chain(table.foot.rows.iter());
    let mut any = false;
    for row in rows {
        out.push_str("|-\n");
        let header = table.head.rows.iter().any(|head| std::ptr::eq(head, row));
        for (index, cell) in row.cells.iter().enumerate() {
            out.push(if header { '!' } else { '|' });
            if index > 0 {
                out.push(if header { '!' } else { '|' });
            }
            for (block_index, block) in cell.blocks.iter().enumerate() {
                if block_index > 0 {
                    out.push_str("<br />");
                }
                match block {
                    Block::Plain(inlines) | Block::Para(inlines) => write_inlines(inlines, out),
                    other => write_blocks(std::slice::from_ref(other), out),
                }
            }
            out.push('\n');
        }
        any = true;
    }
    if any {
        out.pop();
    }
    out.push_str("\n|}");
}
fn write_inlines(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(s) => write_mediawiki_text(s, out),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push(' '),
            Inline::LineBreak => out.push_str("<br />\n"),
            Inline::Emph(xs) | Inline::Underline(xs) => wrap(xs, "''", out),
            Inline::Strong(xs) | Inline::SmallCaps(xs) => wrap(xs, "'''", out),
            Inline::Strikeout(xs) => wrap(xs, "<s>", out),
            Inline::Superscript(xs) => wrap(xs, "<sup>", out),
            Inline::Subscript(xs) => wrap(xs, "<sub>", out),
            Inline::Quoted(kind, xs) => {
                out.push(if *kind == QuoteType::SingleQuote {
                    '\''
                } else {
                    '"'
                });
                write_inlines(xs, out);
                out.push(if *kind == QuoteType::SingleQuote {
                    '\''
                } else {
                    '"'
                });
            }
            Inline::Code(_, text) => {
                out.push_str("<code>");
                escape_code(text, out);
                out.push_str("</code>");
            }
            Inline::Math(MathType::InlineMath, text) => {
                out.push_str("<math>");
                out.push_str(text);
                out.push_str("</math>");
            }
            Inline::Math(MathType::DisplayMath, text) => {
                out.push_str("<math display=\"block\">");
                out.push_str(text);
                out.push_str("</math>");
            }
            Inline::RawInline(_, text) => out.push_str(text),
            Inline::Link(_, label, target) => {
                if is_external_url(&target.url) {
                    let plain_label = simple_link_label(label);
                    if label.is_empty() || plain_label.as_deref() == Some(target.url.as_str()) {
                        out.push_str(&target.url);
                    } else {
                        out.push('[');
                        out.push_str(&target.url);
                        if !label.is_empty() {
                            out.push(' ');
                            write_inlines(label, out);
                        }
                        out.push(']');
                    }
                } else {
                    let page = target.url.strip_prefix('/').unwrap_or(&target.url);
                    out.push_str("[[");
                    out.push_str(page);
                    if !label.is_empty() && simple_link_label(label).as_deref() != Some(page) {
                        out.push('|');
                        write_inlines(label, out);
                    }
                    out.push_str("]]");
                }
            }
            Inline::Image(_, label, target) => {
                out.push_str("[[File:");
                out.push_str(&target.url);
                if !label.is_empty() {
                    out.push_str("|alt=");
                    write_inlines(label, out);
                }
                out.push_str("]]");
            }
            Inline::Cite(_, xs) | Inline::Span(_, xs) => write_inlines(xs, out),
            Inline::Note(_) => {}
        }
    }
}
fn wrap(xs: &[Inline], marker: &str, out: &mut String) {
    out.push_str(marker);
    write_inlines(xs, out);
    out.push_str(marker);
}
fn simple_link_label(inlines: &[Inline]) -> Option<String> {
    let mut label = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(text) => label.push_str(text),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => label.push(' '),
            _ => return None,
        }
    }
    Some(label)
}
fn is_external_url(url: &str) -> bool {
    let Some((scheme, remainder)) = url.split_once(':') else {
        return false;
    };
    let mut characters = scheme.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic()
        || !characters.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
    {
        return false;
    }

    remainder.starts_with("//")
        || matches!(
            scheme.to_ascii_lowercase().as_str(),
            "mailto" | "news" | "nntp" | "tel"
        )
}
fn escape_code(text: &str, out: &mut String) {
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(character),
        }
    }
}
fn write_mediawiki_text(text: &str, out: &mut String) {
    for (open, _) in text.match_indices('[') {
        let tail = &text[open + 1..];
        if let Some(close) = tail.find(']') {
            if is_external_url(&tail[..close]) {
                out.push_str("<nowiki>");
                out.push_str(text);
                out.push_str("</nowiki>");
                return;
            }
        }
    }
    out.push_str(text);
}
fn escape_text(text: &str) -> String {
    let mut escaped = String::new();
    for character in text.chars() {
        if matches!(character, '[' | ']') {
            escaped.push_str("&#");
            escaped.push_str(&(character as u32).to_string());
            escaped.push(';');
        } else {
            escaped.push(character);
        }
    }
    escaped
}
