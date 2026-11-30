//! Native writer for ZimWiki syntax.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline};
use folio_core::resource::ConversionContext;

pub struct ZimWikiWriter;

impl Writer for ZimWikiWriter {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut rendered_document = document.clone();
        replace_notes_in_blocks(&mut rendered_document.blocks);
        let mut output = String::new();
        write_blocks(&rendered_document.blocks, &mut output, 0);
        if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("zimwiki", format!("failed writing output: {error}")))
    }
}

fn replace_notes_in_blocks(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                replace_notes_in_inlines(inlines);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    replace_notes_in_inlines(line);
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                replace_notes_in_blocks(children);
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    replace_notes_in_blocks(item);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    replace_notes_in_inlines(term);
                    for definition in definitions {
                        replace_notes_in_blocks(definition);
                    }
                }
            }
            Block::Table(table) => {
                if let Some(short) = &mut table.caption.short {
                    replace_notes_in_inlines(short);
                }
                replace_notes_in_blocks(&mut table.caption.long);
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
                        replace_notes_in_blocks(&mut cell.blocks);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                if let Some(short) = &mut caption.short {
                    replace_notes_in_inlines(short);
                }
                replace_notes_in_blocks(&mut caption.long);
                replace_notes_in_blocks(content);
            }
            Block::CodeBlock(_, _) | Block::HorizontalRule | Block::RawBlock(_, _) => {}
        }
    }
}

fn replace_notes_in_inlines(inlines: &mut Vec<Inline>) {
    let mut has_previous = false;
    let mut previous_space = false;
    for inline in inlines {
        match inline {
            Inline::Note(blocks) => {
                let mut note_blocks = blocks.clone();
                replace_notes_in_blocks(&mut note_blocks);
                let mut body = String::new();
                write_blocks(&note_blocks, &mut body, 0);
                let prefix = if has_previous && !previous_space {
                    " "
                } else {
                    ""
                };
                *inline = Inline::RawInline(
                    "zimwiki".into(),
                    format!("{prefix}**{{Note:** {}**}}**", body.trim()),
                );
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
            | Inline::Cite(_, children) => replace_notes_in_inlines(children),
            Inline::Link(_, children, _) | Inline::Image(_, children, _) => {
                replace_notes_in_inlines(children);
            }
            Inline::Str(_)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Code(_, _)
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
        previous_space = matches!(
            inline,
            Inline::Space | Inline::SoftBreak | Inline::LineBreak
        );
        has_previous = true;
    }
}

fn write_blocks(blocks: &[Block], out: &mut String, depth: usize) {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 && !out.ends_with("\n\n") {
            out.push_str("\n\n");
        }
        match block {
            Block::Plain(xs) | Block::Para(xs) => write_inlines(xs, out),
            Block::Header(level, _, xs) => {
                let marks = "=".repeat((7 - (*level).clamp(1, 6)) as usize);
                out.push_str(&marks);
                out.push(' ');
                write_inlines(xs, out);
                out.push(' ');
                out.push_str(&marks);
            }
            Block::CodeBlock(_, text) => {
                out.push_str("'''\n");
                out.push_str(text);
                if !text.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("'''");
            }
            Block::BulletList(items) => write_list(items, false, depth, out),
            Block::OrderedList(_, items) => write_list(items, true, depth, out),
            Block::BlockQuote(children) => {
                out.push_str("> ");
                write_blocks(children, out, depth);
            }
            Block::LineBlock(lines) => {
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        out.push_str("\\\\\n");
                    }
                    write_inlines(line, out);
                }
            }
            Block::HorizontalRule => out.push_str("----"),
            Block::Div(_, children) => write_blocks(children, out, depth),
            Block::RawBlock(format, text) if format == "zimwiki" => out.push_str(text),
            Block::RawBlock(_, _) => {}
            Block::DefinitionList(items) => {
                for (index, (term, definitions)) in items.iter().enumerate() {
                    if index > 0 {
                        out.push_str("\n\n");
                    }
                    write_inlines(term, out);
                    out.push_str(" :: ");
                    for definition in definitions {
                        write_blocks(definition, out, depth + 1);
                    }
                }
            }
            Block::Table(table) => {
                for row in table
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
                {
                    out.push('|');
                    for cell in &row.cells {
                        for block in &cell.blocks {
                            write_blocks(std::slice::from_ref(block), out, depth);
                        }
                        out.push('|');
                    }
                    out.push('\n');
                }
                while out.ends_with('\n') {
                    out.pop();
                }
            }
            Block::Figure(_, caption, children) => {
                write_blocks(children, out, depth);
                if !caption.long.is_empty() {
                    out.push_str("\n\n");
                    write_blocks(&caption.long, out, depth);
                }
            }
        }
    }
}

fn write_list(items: &[Vec<Block>], ordered: bool, depth: usize, out: &mut String) {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&"\t".repeat(depth));
        out.push_str(if ordered { "- " } else { "* " });
        for (block_index, block) in item.iter().enumerate() {
            if block_index > 0 {
                out.push('\n');
            }
            write_blocks(std::slice::from_ref(block), out, depth + 1);
        }
    }
}

fn write_inlines(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => out.push_str(text),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push('\n'),
            Inline::LineBreak => out.push_str("\\\\\n"),
            Inline::Emph(xs) | Inline::Underline(xs) => wrap(xs, "//", out),
            Inline::Strong(xs) => wrap(xs, "**", out),
            Inline::Strikeout(xs) => {
                wrap(xs, "<del>", out);
            }
            Inline::Superscript(xs) => wrap(xs, "<sup>", out),
            Inline::Subscript(xs) => wrap(xs, "<sub>", out),
            Inline::SmallCaps(xs) => write_inlines(xs, out),
            Inline::Quoted(_, xs) | Inline::Span(_, xs) | Inline::Cite(_, xs) => {
                write_inlines(xs, out)
            }
            Inline::Code(_, text) => {
                out.push_str("''");
                out.push_str(text);
                out.push_str("''");
            }
            Inline::Math(_, text) => {
                out.push_str("<math>");
                out.push_str(text);
                out.push_str("</math>");
            }
            Inline::RawInline(format, text) if format == "zimwiki" => out.push_str(text),
            Inline::RawInline(_, _) => {}
            Inline::Link(_, label, target) => {
                out.push_str("[[");
                out.push_str(&target.url);
                if !label.is_empty() {
                    out.push('|');
                    write_inlines(label, out);
                }
                out.push_str("]]");
            }
            Inline::Image(_, label, target) => {
                out.push_str("{{");
                out.push_str(&target.url);
                if !label.is_empty() {
                    out.push('|');
                    write_inlines(label, out);
                }
                out.push_str("}}");
            }
            Inline::Note(_) => {}
        }
    }
}

fn wrap(inlines: &[Inline], marker: &str, out: &mut String) {
    out.push_str(marker);
    write_inlines(inlines, out);
    out.push_str(match marker {
        "<del>" => "</del>",
        "<sup>" => "</sup>",
        "<sub>" => "</sub>",
        _ => marker,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::model::{Attr, Target};

    fn text(value: &str) -> Vec<Inline> {
        vec![Inline::Str(value.into())]
    }

    #[test]
    fn heading_markers_links_and_literal_markup_keep_adjacency() {
        let mut output = String::new();
        write_blocks(
            &[
                Block::Header(1, Attr::empty(), text("Title")),
                Block::Para(vec![
                    Inline::Str("literal **".into()),
                    Inline::Link(
                        Attr::empty(),
                        text("linked"),
                        Target {
                            url: "Page Name".into(),
                            title: String::new(),
                        },
                    ),
                    Inline::Str("** end".into()),
                ]),
            ],
            &mut output,
            0,
        );
        assert_eq!(
            output,
            "====== Title ======\n\nliteral **[[Page Name|linked]]** end"
        );
    }

    #[test]
    fn nested_lists_and_empty_items_keep_markers() {
        let mut output = String::new();
        write_blocks(
            &[Block::BulletList(vec![
                vec![
                    Block::Plain(text("parent")),
                    Block::BulletList(vec![vec![Block::Plain(text("child"))], vec![]]),
                ],
                vec![],
            ])],
            &mut output,
            0,
        );
        assert_eq!(output, "* parent\n\t* child\n\t* \n* ");
    }

    #[test]
    fn checkbox_raw_html_is_dropped_and_empty_document_is_empty() {
        let mut output = String::new();
        write_inlines(
            &[
                Inline::Str("before".into()),
                Inline::RawInline("html".into(), "<input type=checkbox checked>".into()),
                Inline::Str("after".into()),
            ],
            &mut output,
        );
        assert_eq!(output, "beforeafter");
        output.clear();
        write_blocks(&[], &mut output, 0);
        assert!(output.is_empty());
    }

    #[test]
    fn inline_notes_use_zimwiki_note_markup() {
        let mut blocks = vec![Block::Para(vec![Inline::Note(vec![Block::Para(text(
            "Secret note content.",
        ))])])];
        replace_notes_in_blocks(&mut blocks);
        let mut output = String::new();
        write_blocks(&blocks, &mut output, 0);
        assert_eq!(output, "**{Note:** Secret note content.**}**");

        let mut blocks = vec![Block::Para(vec![
            Inline::Str("before".into()),
            Inline::Space,
            Inline::Note(vec![Block::Para(text("note"))]),
            Inline::Space,
            Inline::Str("after".into()),
        ])];
        replace_notes_in_blocks(&mut blocks);
        let mut output = String::new();
        write_blocks(&blocks, &mut output, 0);
        assert_eq!(output, "before **{Note:** note**}** after");
    }

    #[test]
    fn minimal_document_renders_plain_text() {
        let mut output = String::new();
        write_blocks(&[Block::Para(text("hello"))], &mut output, 0);
        assert_eq!(output, "hello");
    }

    #[test]
    fn code_and_format_specific_raw_are_preserved() {
        let mut output = String::new();
        write_inlines(
            &[
                Inline::Code(Attr::empty(), "<tag>".into()),
                Inline::RawInline("zimwiki".into(), "<nowiki>raw</nowiki>".into()),
                Inline::RawInline("zimwiki".into(), "[ ]".into()),
            ],
            &mut output,
        );
        assert_eq!(output, "''<tag>''<nowiki>raw</nowiki>[ ]");
    }
}
