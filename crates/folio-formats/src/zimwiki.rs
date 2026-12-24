//! Writer for Zim desktop wiki syntax.

use crate::layout::{Doc, text};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template;
use crate::wiki::grid::{column_alignment, has_head, pad_columns, unspanned_body, unspanned_head};
use crate::wiki::{
    blocks_to_inlines, curly_quotes, image_query, is_autolink, page_target, stringify,
    stringify_blocks,
};
use crate::writer::WrapMode;
use folio_core::model::{Alignment, Attr, Block, Cell, Document, Inline, MathType, Table};
use folio_core::resource::ConversionContext;

pub struct ZimWikiWriter;

impl Writer for ZimWikiWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut renderer = Renderer {
            keep_line_ends: options.wrap == WrapMode::Preserve,
            ..Renderer::default()
        };
        let variables = template::begin(document, options, &mut renderer)?;
        let mut output = renderer.blocks(&document.blocks);
        if let Some(variables) = variables {
            output = template::fill("zimwiki", options, variables, text(&output))?;
        } else if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("zimwiki", format!("failed writing output: {error}")))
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
    /// Number of enclosing bullet and ordered lists.
    lists: usize,
    in_table: bool,
}

impl Renderer {
    fn blocks(&mut self, blocks: &[Block]) -> String {
        let rendered: Vec<_> = blocks.iter().map(|block| self.block(block)).collect();
        let mut output = String::new();
        for (index, block) in rendered.iter().enumerate() {
            if index > 0 {
                let closes_list_item = matches!(
                    &blocks[index - 1],
                    Block::RawBlock(format, text) if format == "html" && text.trim() == "</li>"
                );
                let closes_list = matches!(
                    &blocks[index],
                    Block::RawBlock(format, text) if format == "html" && matches!(text.trim(), "</ul>" | "</ol>")
                );
                let closing_raw_tags = closes_list_item && closes_list;
                output.push_str(if closing_raw_tags { "\n\n" } else { "\n" });
            }
            output.push_str(block);
        }
        output
    }

    fn block(&mut self, block: &Block) -> String {
        match block {
            Block::Plain(inlines) => self.inlines(inlines),
            Block::Para(inlines) => self.inlines(inlines) + self.outside_list_end(),
            Block::LineBlock(lines) => {
                let lines: Vec<_> = lines.iter().map(|line| self.inlines(line)).collect();
                lines.join(self.line_break()) + self.outside_list_end()
            }
            Block::Header(level, _, inlines) => {
                let marks = "=".repeat(usize::try_from(7 - *level).unwrap_or(0));
                format!("{marks} {} {marks}\n", self.inlines(inlines))
            }
            Block::CodeBlock(attr, code) => match attr.classes.first() {
                Some(class) => format!(
                    "{{{{{{code: lang=\"{}\" linenumbers=\"True\"\n{code}\n}}}}}}\n",
                    zim_language(class)
                ),
                None => format!("'''\n{code}\n'''\n"),
            },
            Block::RawBlock(format, text) if format == "zimwiki" => text.clone(),
            Block::RawBlock(_, _) => String::new(),
            Block::BlockQuote(children) => self
                .blocks(children)
                .lines()
                .map(|line| format!("> {line}\n"))
                .collect(),
            Block::BulletList(items) => self.list(items, |_| "* ".to_owned()),
            Block::OrderedList(_, items) => self.list(items, |index| format!("{}. ", index + 1)),
            Block::DefinitionList(items) => {
                let indent = "\t".repeat(self.lists);
                let items: Vec<_> = items
                    .iter()
                    .map(|(term, definitions)| {
                        let term = self.inlines(term);
                        let definitions: String = definitions
                            .iter()
                            .map(|definition| self.blocks(definition))
                            .collect();
                        format!("{indent}* **{term}** {definitions}")
                    })
                    .collect();
                items.join("\n")
            }
            Block::HorizontalRule => "\n----\n".to_owned(),
            Block::Table(table) => self.table(table),
            Block::Div(_, children) => self.blocks(children) + "\n",
            Block::Figure(_, caption, children) => {
                let mut parts = children.clone();
                if !caption.long.is_empty() {
                    parts.push(Block::Div(Attr::empty(), caption.long.clone()));
                }
                self.blocks(&parts) + "\n"
            }
        }
    }

    fn outside_list_end(&self) -> &'static str {
        if self.lists == 0 { "\n" } else { "" }
    }

    fn list(&mut self, items: &[Vec<Block>], marker: impl Fn(usize) -> String) -> String {
        let indent = "\t".repeat(self.lists);
        self.lists += 1;
        let items: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(index, item)| format!("{indent}{}{}", marker(index), self.blocks(item)))
            .collect();
        self.lists -= 1;
        items.join("\n") + self.outside_list_end()
    }

    fn table(&mut self, table: &Table) -> String {
        let mut output = String::new();
        let caption = blocks_to_inlines(&table.caption.long);
        if !caption.is_empty() {
            output.push_str(&self.inlines(&caption));
            output.push('\n');
        }
        let outer = std::mem::replace(&mut self.in_table, true);
        let has_head = has_head(table);
        let mut rows: Vec<_> = unspanned_head(table)
            .skip(1)
            .chain(unspanned_body(table))
            .map(|row| self.table_row(&row))
            .collect();
        self.in_table = outer;
        // Zim tables always have a header, so the first row doubles as one.
        let head: Option<Vec<String>> = if has_head {
            unspanned_head(table).next().map(|row| {
                row.iter()
                    .map(|cell| cell.map(|cell| escape(&stringify_blocks(&cell.blocks))))
                    .map(Option::unwrap_or_default)
                    .collect()
            })
        } else {
            rows.first().cloned()
        };
        let Some(head) = head else {
            output.push_str("||\n");
            return output;
        };
        rows.insert(0, head);
        let widths = pad_columns(table, &mut rows, usize::from(has_head));
        let rules = widths
            .iter()
            .enumerate()
            .map(|(column, width)| match column_alignment(table, column) {
                Alignment::Default => "-".repeat(*width),
                Alignment::Left => format!(":{}", "-".repeat(width.saturating_sub(1))),
                Alignment::Right => format!("{}:", "-".repeat(width.saturating_sub(1))),
                Alignment::Center => format!(":{}:", "-".repeat(width.saturating_sub(2))),
            })
            .collect();
        if !table.columns.is_empty() {
            rows.insert(1, rules);
        }
        for row in &rows {
            output.push_str(&format!("|{}|\n", row.join("|")));
        }
        output
    }

    fn table_row(&mut self, cells: &[Option<&Cell>]) -> Vec<String> {
        cells
            .iter()
            .map(|cell| {
                cell.map(|cell| self.blocks(&cell.blocks))
                    .unwrap_or_default()
            })
            .collect()
    }

    fn line_break(&self) -> &'static str {
        if self.in_table { "\\n" } else { "\n" }
    }

    fn inlines(&mut self, inlines: &[Inline]) -> String {
        inlines.iter().map(|inline| self.inline(inline)).collect()
    }

    fn wrapped(&mut self, open: &str, inlines: &[Inline], close: &str) -> String {
        format!("{open}{}{close}", self.inlines(inlines))
    }

    fn inline(&mut self, inline: &Inline) -> String {
        match inline {
            Inline::Str(text) => {
                let text = escape(text);
                if self.in_table {
                    text.replace('|', "\\|")
                } else {
                    text
                }
            }
            Inline::SoftBreak if self.keep_line_ends => "\n".to_owned(),
            Inline::Space | Inline::SoftBreak => " ".to_owned(),
            Inline::LineBreak => self.line_break().to_owned(),
            Inline::Emph(children) => self.wrapped("//", children, "//"),
            Inline::Strong(children) => self.wrapped("**", children, "**"),
            Inline::Underline(children) => self.wrapped("__", children, "__"),
            Inline::Strikeout(children) => self.wrapped("~~", children, "~~"),
            Inline::Superscript(children) => self.wrapped("^{", children, "}"),
            Inline::Subscript(children) => self.wrapped("_{", children, "}"),
            Inline::SmallCaps(children) | Inline::Cite(_, children) | Inline::Span(_, children) => {
                self.inlines(children)
            }
            Inline::Quoted(kind, children) => {
                let (open, close) = curly_quotes(*kind);
                self.wrapped(&open.to_string(), children, &close.to_string())
            }
            Inline::Code(_, code) => format!("''{code}''"),
            Inline::Math(MathType::InlineMath, formula) => format!("${formula}$"),
            Inline::Math(MathType::DisplayMath, formula) => format!("$${formula}$$"),
            Inline::RawInline(format, text) if format == "zimwiki" => text.clone(),
            Inline::RawInline(_, _) => String::new(),
            Inline::Link(_, label, target) => match label.as_slice() {
                [Inline::Str(text)] if target.url.starts_with("mailto:") => format!("<{text}>"),
                label if is_autolink(label, &target.url) => target.url.clone(),
                _ if self.in_table => format!("[[{}]]", page_target(&target.url)),
                label => {
                    let parts = label
                        .split(|inline| self.keep_line_ends && matches!(inline, Inline::SoftBreak));
                    let lines = parts.map(stringify).collect::<Vec<_>>();
                    format!("[[{}|{}]]", page_target(&target.url), lines.join("\n"))
                }
            },
            Inline::Image(attr, label, target) => {
                let text = if self.in_table {
                    String::new()
                } else if target.title.is_empty() {
                    self.inlines(label)
                } else {
                    target.title.clone()
                };
                let separator = if text.is_empty() && (self.in_table || label.is_empty()) {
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
                let text = self.blocks(blocks);
                format!(" **{{Note:** {}**}}**", text.trim_end())
            }
        }
    }
}

/// Protect the double characters that switch formatting on and off.
fn escape(text: &str) -> String {
    ["__", "**", "~~", "//"]
        .iter()
        .fold(text.to_owned(), |text, markup| {
            text.replace(markup, &format!("''{markup}''"))
        })
}

/// The source view plugin's name for a class, where it differs.
fn zim_language(class: &str) -> &str {
    match class {
        "bash" => "sh",
        "javascript" => "js",
        "winbatch" => "dosbatch",
        class => class,
    }
}
