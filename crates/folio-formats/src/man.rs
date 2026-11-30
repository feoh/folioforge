//! A native writer for the man output format.
//!
//! Text is escaped for roff rather than passed through as executable requests;
//! raw-format nodes are therefore rendered as ordinary text.

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, QuoteType};
use folio_core::resource::ConversionContext;

pub struct ManWriter;

impl Writer for ManWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut output = String::new();
        for block in &document.blocks {
            write_block(block, &mut output);
        }
        while output.ends_with('\n') {
            output.pop();
        }
        let mut output = options
            .template
            .render(document, &output, "man", options.standalone, roff_escape)
            .map_err(|error| FormatError::new("man", error.to_string()))?;
        if !options.standalone && !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("man", format!("failed writing output: {error}")))
    }
}

fn write_block(block: &Block, output: &mut String) {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => {
            if !ends_in_section_request(output) {
                output.push_str(".PP\n");
            }
            write_inlines(inlines, output);
            output.push('\n');
        }
        Block::Header(level, _, inlines) => {
            output.push_str(if *level <= 1 { ".SH " } else { ".SS " });
            output.push_str(&roff_escape(&inline_text(inlines)));
            output.push('\n');
        }
        Block::CodeBlock(_, text) => {
            if !output.ends_with(".IP\n") {
                output.push_str(".IP\n");
            }
            output.push_str(".EX\n");
            for line in text.lines() {
                output.push_str(&roff_escape(line));
                output.push('\n');
            }
            output.push_str(".EE\n");
        }
        Block::BlockQuote(blocks) | Block::Div(_, blocks) => {
            output.push_str(".RS\n");
            for child in blocks {
                write_block(child, output);
            }
            output.push_str(".RE\n");
        }
        Block::BulletList(items) => {
            for item in items {
                output.push_str(".IP \\(bu 2\n");
                write_list_item(item, output);
            }
            output.push_str(".IP\n");
        }
        Block::OrderedList(_, items) => {
            for (index, item) in items.iter().enumerate() {
                output.push_str(".IP \"");
                output.push_str(&(index + 1).to_string());
                output.push_str(".\" 2\n");
                write_list_item(item, output);
            }
            output.push_str(".IP\n");
        }
        Block::LineBlock(lines) => {
            output.push_str(".PP\n");
            for line in lines {
                write_inlines(line, output);
                output.push_str("\\\\\n");
            }
        }
        Block::DefinitionList(items) => {
            for (term, definitions) in items {
                output.push_str(".TP\n");
                write_inlines(term, output);
                output.push('\n');
                for definition in definitions {
                    write_list_item(definition, output);
                }
            }
        }
        Block::HorizontalRule => output.push_str(".PP\n\\l'\\n(.lu'\n"),
        Block::RawBlock(_, text) => {
            output.push_str(".PP\n");
            output.push_str(&roff_escape(text));
            output.push('\n');
        }
        Block::Table(table) => {
            output.push_str(".PP\n");
            for row in
                table
                    .head
                    .rows
                    .iter()
                    .chain(table.bodies.iter().flat_map(|body| {
                        body.intermediate_head.iter().chain(body.body_rows.iter())
                    }))
                    .chain(table.foot.rows.iter())
            {
                for (index, cell) in row.cells.iter().enumerate() {
                    if index > 0 {
                        output.push_str("  |  ");
                    }
                    for block in &cell.blocks {
                        match block {
                            Block::Plain(inlines) | Block::Para(inlines) => {
                                write_inlines(inlines, output)
                            }
                            _ => write_block(block, output),
                        }
                    }
                }
                output.push('\n');
            }
        }
        Block::Figure(_, caption, blocks) => {
            for child in blocks {
                write_block(child, output);
            }
            if !caption.long.is_empty() {
                output.push_str(".PP\n\\f[B]");
                for child in &caption.long {
                    write_block(child, output);
                }
                output.push_str("\\f[R]\n");
            }
        }
    }
}

fn write_list_item(blocks: &[Block], output: &mut String) {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            output.push_str(".br\n");
        }
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                write_inlines(inlines, output);
                output.push('\n');
            }
            _ => write_block(block, output),
        }
    }
}

fn ends_in_section_request(output: &str) -> bool {
    output
        .lines()
        .last()
        .is_some_and(|line| line.starts_with(".SH ") || line.starts_with(".SS "))
}

fn write_inlines(inlines: &[Inline], output: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => output.push_str(&roff_escape(text)),
            Inline::Space => output.push(' '),
            Inline::SoftBreak => output.push(' '),
            Inline::LineBreak => output.push_str("\\\\\n"),
            Inline::Emph(children) | Inline::Underline(children) => {
                styled(children, "\\f[I]", output)
            }
            Inline::Strong(children) | Inline::SmallCaps(children) => {
                styled(children, "\\f[B]", output)
            }
            Inline::Strikeout(children) => write_inlines(children, output),
            Inline::Superscript(children) | Inline::Subscript(children) => {
                write_inlines(children, output)
            }
            Inline::Quoted(kind, children) => {
                output.push(if *kind == QuoteType::SingleQuote {
                    '\''
                } else {
                    '"'
                });
                write_inlines(children, output);
                output.push(if *kind == QuoteType::SingleQuote {
                    '\''
                } else {
                    '"'
                });
            }
            Inline::Code(_, text) => styled_text(text, "\\f[CR]", output),
            Inline::Math(_, text) | Inline::RawInline(_, text) => {
                output.push_str(&roff_escape(text))
            }
            Inline::Link(_, children, target) => {
                write_inlines(children, output);
                if !target.url.is_empty() {
                    output.push_str(" (\\f[I]");
                    output.push_str(&roff_escape(&target.url));
                    output.push_str("\\f[R])");
                }
            }
            Inline::Image(_, children, target) => {
                if target.url.is_empty() {
                    write_inlines(children, output);
                } else {
                    output.push_str("[IMAGE: \\c\n.UR ");
                    output.push_str(&roff_escape_url(&target.url));
                    output.push('\n');
                    write_inlines(children, output);
                    output.push_str("\n.UE \\c\n]");
                }
            }
            Inline::Note(blocks) => {
                output.push_str(" (note: ");
                for block in blocks {
                    if let Block::Plain(inlines) | Block::Para(inlines) = block {
                        write_inlines(inlines, output);
                    }
                }
                output.push(')');
            }
            Inline::Cite(_, children) | Inline::Span(_, children) => {
                write_inlines(children, output)
            }
        }
    }
}

fn styled(children: &[Inline], start: &str, output: &mut String) {
    output.push_str(start);
    write_inlines(children, output);
    output.push_str("\\f[R]");
}

fn styled_text(text: &str, start: &str, output: &mut String) {
    output.push_str(start);
    output.push_str(&roff_escape(text));
    output.push_str("\\f[R]");
}

fn inline_text(inlines: &[Inline]) -> String {
    let mut output = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                output.push_str(text)
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => output.push(' '),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => output.push_str(&inline_text(children)),
            Inline::RawInline(_, text) => output.push_str(text),
            Inline::Note(_) => {}
        }
    }
    output
}

fn roff_escape_url(url: &str) -> String {
    let mut result = String::with_capacity(url.len());
    for ch in url.chars() {
        match ch {
            '\\' => result.push_str("%5C"),
            '\r' => result.push_str("%0D"),
            '\n' => result.push_str("%0A"),
            _ => result.push(ch),
        }
    }
    result
}

pub(crate) fn roff_escape(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for (index, ch) in text.chars().enumerate() {
        match ch {
            '\\' => result.push_str("\\e"),
            '-' => result.push_str("\\-"),
            '\n' => result.push_str("\n\\&"),
            '.' | '\'' if index == 0 => {
                result.push_str("\\&");
                result.push(ch);
            }
            _ => result.push(ch),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::roff_escape_url;

    #[test]
    fn image_urls_cannot_inject_roff_requests() {
        assert_eq!(
            roff_escape_url("https://example.invalid/a\\b\n.TH evil"),
            "https://example.invalid/a%5Cb%0A.TH evil"
        );
    }
}
