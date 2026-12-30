//! Writer for DokuWiki syntax.
//!
//! A list item holds one line of text, optionally followed by a nested list or
//! a code block. Any other item is put in the Wrap plugin's `<WRAP>` markup.

use crate::extensions::Extensions;
use crate::layout::{Doc, text};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template;
use crate::wiki::grid::{has_head, pad_columns, unspanned_body, unspanned_head};
use crate::wiki::{
    blocks_to_inlines, curly_quotes, image_query, is_autolink, page_target, stringify_with,
};
use crate::writer::WrapMode;
use folio_core::model::{Block, Cell, Document, Inline, MathType, Table};
use folio_core::resource::ConversionContext;
use std::borrow::Cow;

pub struct DokuWikiWriter;

impl Writer for DokuWikiWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut renderer = Renderer {
            keep_line_ends: options.wrap == WrapMode::Preserve,
            keep_html: Extensions::of_writer("dokuwiki", options).has("raw_html"),
            ..Renderer::default()
        };
        let variables = template::begin(document, options, &mut renderer)?;
        let mut output = renderer.blocks(&document.blocks);
        if let Some(variables) = variables {
            output = template::fill("dokuwiki", options, variables, text(&output))?;
        } else if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes()).map_err(|error| {
            FormatError::new("dokuwiki", format!("failed writing output: {error}"))
        })
    }
}

impl template::FragmentWriter for Renderer {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        Ok(text(Renderer::inlines(self, inlines).trim_end_matches(' ')))
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let source = Renderer::blocks(self, blocks);
        Ok(text(source.strip_suffix('\n').unwrap_or(&source)))
    }
}

#[derive(Default)]
struct Renderer {
    /// Write soft breaks as line ends.
    keep_line_ends: bool,
    /// The `raw_html` extension: keep raw HTML in `<html>` tags.
    keep_html: bool,
    /// Number of enclosing block quotes.
    quotes: usize,
    /// Number of enclosing lists.
    lists: usize,
    /// Inside a table cell, which has to stay on one line.
    in_cell: bool,
}

/// Raw blocks in the same format that follow each other are one block.
fn joined_raw_blocks(blocks: &[Block]) -> Vec<Cow<'_, Block>> {
    let mut joined: Vec<Cow<'_, Block>> = Vec::with_capacity(blocks.len());
    for block in blocks {
        if let Block::RawBlock(format, source) = block
            && let Some(last) = joined.last_mut()
            && matches!(last.as_ref(), Block::RawBlock(before, _) if before.eq_ignore_ascii_case(format))
        {
            if let Block::RawBlock(_, before) = last.to_mut() {
                before.push('\n');
                before.push_str(source);
            }
            continue;
        }
        joined.push(Cow::Borrowed(block));
    }
    joined
}

impl Renderer {
    fn blocks(&mut self, blocks: &[Block]) -> String {
        let blocks = joined_raw_blocks(blocks);
        let rendered = blocks.iter().map(|block| {
            let mut text = self.block(block);
            if self.in_cell && text.ends_with('\n') {
                text.pop();
            }
            text
        });
        let rendered: Vec<_> = rendered.collect();
        rendered.join(if self.in_cell { "\n\n" } else { "\n" })
    }

    fn block(&mut self, block: &Block) -> String {
        match block {
            Block::Plain(inlines) => self.inlines(inlines),
            Block::Para(inlines) => {
                let text = self.inlines(inlines);
                self.paragraph(&text)
            }
            Block::LineBlock(lines) => {
                let lines: Vec<_> = lines.iter().map(|line| self.inlines(line)).collect();
                let text = lines.join(self.line_break());
                self.paragraph(&text)
            }
            Block::Header(level, _, inlines) => {
                let marks = "=".repeat(usize::try_from(7 - *level).unwrap_or(0));
                let soft_break = if self.keep_line_ends { "\n" } else { " " };
                let text = stringify_with(inlines, soft_break);
                format!("{marks} {} {marks}\n", escape(&text))
            }
            Block::CodeBlock(attr, code) => {
                let language = attr
                    .classes
                    .first()
                    .map_or_else(String::new, |class| format!(" {}", geshi_language(class)));
                let end = if code.ends_with('\n') { "" } else { "\n" };
                format!(
                    "{}<code{language}>\n{code}{end}</code>\n",
                    self.quote_prefix()
                )
            }
            Block::RawBlock(format, text) if format.eq_ignore_ascii_case("dokuwiki") => {
                text.clone()
            }
            Block::RawBlock(format, text)
                if self.keep_html && format.eq_ignore_ascii_case("html") =>
            {
                format!("<HTML>\n{text}\n</HTML>")
            }
            Block::RawBlock(_, _) => String::new(),
            Block::BlockQuote(children) => {
                self.quotes += 1;
                let text = self.blocks(children);
                self.quotes -= 1;
                text
            }
            Block::BulletList(items) => self.bullet_list(items),
            Block::OrderedList(_, items) => self.ordered_list(items),
            Block::DefinitionList(items) => self.definition_list(items),
            Block::HorizontalRule => "\n----\n".to_owned(),
            Block::Table(table) => self.table(table),
            Block::Div(_, children) => {
                let text = self.blocks(children);
                text + self.after_list_free_block()
            }
            Block::Figure(_, caption, children) => {
                let mut parts = children.clone();
                if !caption.long.is_empty() {
                    parts.push(Block::Div(
                        folio_core::model::Attr::empty(),
                        caption.long.clone(),
                    ));
                }
                let text = self.blocks(&parts);
                text + self.after_list_free_block()
            }
        }
    }

    /// Blocks inside a list item do not end with an empty line.
    fn after_list_free_block(&self) -> &'static str {
        if self.lists == 0 { "\n" } else { "" }
    }

    fn quote_prefix(&self) -> String {
        if self.quotes == 0 {
            String::new()
        } else {
            format!("{} ", ">".repeat(self.quotes))
        }
    }

    fn paragraph(&self, text: &str) -> String {
        format!(
            "{}{text}{}",
            self.quote_prefix(),
            self.after_list_free_block()
        )
    }

    fn list_items(&mut self, marker: char, items: Vec<String>) -> String {
        let indent = self.lists - usize::from(self.in_cell);
        let start = format!("{}{}{marker} ", self.quote_prefix(), "  ".repeat(indent));
        let items: Vec<_> = items.iter().map(|item| format!("{start}{item}")).collect();
        self.lists -= 1;
        items.join("\n") + self.after_list_free_block()
    }

    fn bullet_list(&mut self, items: &[Vec<Block>]) -> String {
        self.lists += 1;
        let items = items
            .iter()
            .map(|item| {
                let parts: Vec<_> = item.iter().map(|block| self.block(block)).collect();
                // Code follows the only other block of an item on its last line.
                let separator = match item.as_slice() {
                    [_, Block::CodeBlock(_, _)] => "",
                    _ => "\n",
                };
                list_item(item, &parts.join(separator))
            })
            .collect();
        self.list_items('*', items)
    }

    /// The quote marks of an enclosing block quote stand before the numbers
    /// only, not inside the items.
    fn ordered_list(&mut self, items: &[Vec<Block>]) -> String {
        let quotes = std::mem::take(&mut self.quotes);
        self.lists += 1;
        let items = items
            .iter()
            .map(|item| list_item(item, &self.blocks(item)))
            .collect();
        self.quotes = quotes;
        self.list_items('-', items)
    }

    fn definition_list(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) -> String {
        let quotes = std::mem::take(&mut self.quotes);
        self.lists += 1;
        let items = items
            .iter()
            .map(|(term, definitions)| {
                let term = self.inlines(term);
                let parts: Vec<_> = definitions
                    .iter()
                    .map(|definition| self.blocks(definition))
                    .collect();
                if definitions
                    .iter()
                    .all(|definition| is_simple_item(definition))
                {
                    format!("**{term}** {}", parts.join("; "))
                } else {
                    format!("**{term}** <WRAP>\n{}\n</WRAP>", parts.join("\n"))
                }
            })
            .collect();
        self.quotes = quotes;
        self.list_items('*', items)
    }

    fn table(&mut self, table: &Table) -> String {
        let mut output = String::new();
        let caption = blocks_to_inlines(&table.caption.long);
        if !caption.is_empty() {
            output.push_str(&self.inlines(&caption));
            output.push('\n');
        }
        let has_head = has_head(table);
        let mut rows: Vec<_> = unspanned_head(table)
            .skip(usize::from(!has_head))
            .chain(unspanned_body(table))
            .map(|row| self.table_row(&row))
            .collect();
        pad_columns(table, &mut rows, 0);
        for (index, row) in rows.iter().enumerate() {
            let delimiter = if has_head && index == 0 { "^" } else { "|" };
            output.push_str(delimiter);
            for cell in row {
                output.push_str(cell);
                output.push_str(delimiter);
            }
            output.push('\n');
        }
        output
    }

    fn table_row(&mut self, cells: &[Option<&Cell>]) -> Vec<String> {
        let outer = std::mem::replace(&mut self.in_cell, true);
        let quotes = std::mem::take(&mut self.quotes);
        let mut cells: Vec<String> = cells
            .iter()
            .map(|cell| {
                cell.map(|cell| self.blocks(&cell.blocks).replace('\n', "\\\\ "))
                    .unwrap_or_default()
            })
            .collect();
        if cells.is_empty() {
            cells.push(String::new());
        }
        self.in_cell = outer;
        self.quotes = quotes;
        cells
    }

    fn line_break(&self) -> &'static str {
        if self.in_cell { "\n" } else { "\\\\\n" }
    }

    fn inlines(&mut self, inlines: &[Inline]) -> String {
        inlines.iter().map(|inline| self.inline(inline)).collect()
    }

    fn wrapped(&mut self, open: &str, inlines: &[Inline], close: &str) -> String {
        format!("{open}{}{close}", self.inlines(inlines))
    }

    fn inline(&mut self, inline: &Inline) -> String {
        match inline {
            Inline::Str(text) => escape(text),
            Inline::SoftBreak if self.keep_line_ends => "\n".to_owned(),
            Inline::Space | Inline::SoftBreak => " ".to_owned(),
            Inline::LineBreak => self.line_break().to_owned(),
            Inline::Emph(children) => self.wrapped("//", children, "//"),
            Inline::Strong(children) => self.wrapped("**", children, "**"),
            Inline::Underline(children) => self.wrapped("__", children, "__"),
            Inline::Strikeout(children) => self.wrapped("<del>", children, "</del>"),
            Inline::Superscript(children) => self.wrapped("<sup>", children, "</sup>"),
            Inline::Subscript(children) => self.wrapped("<sub>", children, "</sub>"),
            Inline::SmallCaps(children) | Inline::Cite(_, children) | Inline::Span(_, children) => {
                self.inlines(children)
            }
            Inline::Quoted(kind, children) => {
                let (open, close) = curly_quotes(*kind);
                self.wrapped(&open.to_string(), children, &close.to_string())
            }
            Inline::Code(_, code) => format!("''%%{code}%%''"),
            Inline::Math(MathType::InlineMath, formula) => format!("${formula}$"),
            Inline::Math(MathType::DisplayMath, formula) => format!("$${formula}$$"),
            Inline::RawInline(format, text) if format.eq_ignore_ascii_case("dokuwiki") => {
                text.clone()
            }
            Inline::RawInline(format, text)
                if self.keep_html && format.eq_ignore_ascii_case("html") =>
            {
                format!("<html>{text}</html>")
            }
            Inline::RawInline(_, _) => String::new(),
            Inline::Link(_, label, target) => match label.as_slice() {
                [Inline::Str(text)] if target.url.starts_with("mailto:") => format!("<{text}>"),
                label if is_autolink(label, &target.url) => target.url.clone(),
                label => {
                    let label = self.inlines(label);
                    format!("[[{}|{label}]]", page_target(&target.url))
                }
            },
            Inline::Image(attr, label, target) => {
                let text = if target.title.is_empty() {
                    self.inlines(label)
                } else {
                    target.title.clone()
                };
                let separator = if target.title.is_empty() && label.is_empty() {
                    ""
                } else {
                    "|"
                };
                format!(
                    "{{{{{}{}{separator}{text}}}}}",
                    target.url,
                    image_query(attr)
                )
            }
            Inline::Note(blocks) => {
                let quotes = std::mem::take(&mut self.quotes);
                let text = self.blocks(blocks);
                self.quotes = quotes;
                format!("(({text}))")
            }
        }
    }
}

/// Protect the double characters that switch formatting on and off.
fn escape(text: &str) -> String {
    ["__", "**", "//"]
        .iter()
        .fold(text.to_owned(), |text, markup| {
            text.replace(markup, &format!("%%{markup}%%"))
        })
}

/// GeSHi's name for a class, where DokuWiki needs another one.
fn geshi_language(class: &str) -> &str {
    match class {
        "coffee" => "cofeescript",
        "commonlisp" => "lisp",
        "cs" => "csharp",
        "gcc" => "c",
        "html" => "html5",
        "makefile" => "make",
        "objectivec" => "objc",
        "r" => "rsplus",
        "sci" => "scilab",
        "sqlmysql" => "mysql",
        "sqlpostgresql" => "postgresql",
        "xorg" => "xorgconf",
        class => class,
    }
}

/// `text` is the rendered `item`.
fn list_item(item: &[Block], text: &str) -> String {
    if is_simple_item(item) {
        text.to_owned()
    } else {
        format!("<WRAP>\n{text}\n</WRAP>")
    }
}

fn is_simple_item(item: &[Block]) -> bool {
    match item {
        [] => true,
        [Block::Div(_, children)] => is_simple_item(children),
        [Block::Plain(_) | Block::Para(_), Block::CodeBlock(_, _)] => true,
        [Block::Plain(_) | Block::Para(_), lists @ ..] => lists.iter().all(is_simple_sublist),
        _ => false,
    }
}

fn is_simple_sublist(block: &Block) -> bool {
    match block {
        Block::BulletList(items) => items.iter().all(|item| is_simple_item(item)),
        Block::OrderedList(attributes, items) => {
            attributes.start == 1 && items.iter().all(|item| is_simple_item(item))
        }
        Block::DefinitionList(items) => items
            .iter()
            .flat_map(|(_, definitions)| definitions)
            .all(|definition| is_simple_item(definition)),
        _ => false,
    }
}
