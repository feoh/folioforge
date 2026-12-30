//! Writer for XWiki 2.0 syntax.

use crate::layout::blocks::is_uri;
use crate::layout::{Doc, text};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template;
use crate::wiki::grid::{has_head, unspanned_body, unspanned_head};
use crate::wiki::languages::highlighted_language;
use crate::wiki::{curly_quotes, is_autolink};
use folio_core::model::{Attr, Block, Cell, Document, Inline, Table};
use folio_core::resource::ConversionContext;

pub struct XwikiWriter;

impl Writer for XwikiWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut renderer = Renderer::default();
        let variables = template::begin(document, options, &mut renderer)?;
        let mut output = renderer.blocks(&document.blocks);
        if let Some(variables) = variables {
            output = template::fill("xwiki", options, variables, text(&output))?;
        } else if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("xwiki", format!("failed writing output: {error}")))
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
    /// Markers of the enclosing lists; empty outside lists.
    markers: String,
}

impl Renderer {
    fn blocks(&mut self, blocks: &[Block]) -> String {
        let blocks: Vec<_> = blocks.iter().map(|block| self.block(block)).collect();
        blocks.join("\n")
    }

    fn block(&mut self, block: &Block) -> String {
        match block {
            Block::Plain(inlines) => self.inlines(inlines),
            Block::Para(inlines) => self.inlines(inlines) + "\n",
            Block::LineBlock(lines) => {
                let lines: Vec<_> = lines.iter().map(|line| self.inlines(line)).collect();
                lines.join("\\\\") + "\n"
            }
            Block::Header(level, attr, inlines) => {
                let marks = "=".repeat(usize::try_from(*level).unwrap_or(0));
                let text = self.inlines(inlines);
                format!("{marks} {text} {}{marks}\n", anchor(attr))
            }
            Block::CodeBlock(attr, code) => {
                format!("\n{}\n{code}\n{{{{/code}}}}\n", code_macro(attr))
            }
            Block::RawBlock(format, text) if format.eq_ignore_ascii_case("xwiki") => text.clone(),
            Block::RawBlock(_, _) => String::new(),
            Block::BlockQuote(children) => {
                let text = self.blocks(children);
                let lines: Vec<_> = text.split('\n').map(|line| format!(">{line}")).collect();
                lines.join("\n")
            }
            Block::BulletList(items) => self.list('*', items),
            Block::OrderedList(_, items) => self.list('1', items),
            Block::DefinitionList(items) => self.definition_list(items),
            Block::HorizontalRule => "\n----\n".to_owned(),
            Block::Table(table) => self.table(table),
            Block::Div(attr, children) => anchor(attr) + &self.blocks(children),
            Block::Figure(attr, _, children) => {
                format!("(((\n{}{}\n)))", anchor(attr), self.blocks(children))
            }
        }
    }

    /// Only a list outside other lists is followed by an empty line.
    fn list_end(&self) -> &'static str {
        if self.markers.is_empty() { "\n" } else { "" }
    }

    fn list(&mut self, marker: char, items: &[Vec<Block>]) -> String {
        self.markers.push(marker);
        let items: Vec<_> = items
            .iter()
            .map(|item| {
                let text = self.blocks(item);
                format!("{}. {}", self.markers, text.trim())
            })
            .collect();
        self.markers.pop();
        items.join("\n") + self.list_end()
    }

    fn definition_list(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) -> String {
        let outer = self.markers.clone();
        self.markers.push(';');
        let items: Vec<_> = items
            .iter()
            .map(|(term, definitions)| {
                let term = self.inlines(term);
                let definitions: Vec<_> = definitions
                    .iter()
                    .map(|definition| format!("{outer}: {}", self.blocks(definition)))
                    .collect();
                format!("{outer}; {term}\n{}", definitions.join("\n"))
            })
            .collect();
        self.markers = outer;
        items.join("\n") + self.list_end()
    }

    fn table(&mut self, table: &Table) -> String {
        let head = if has_head(table) {
            unspanned_head(table).next()
        } else {
            None
        };
        let head = head.unwrap_or_else(|| vec![None; table.columns.len()]);
        let mut output = self.table_row("|=", &head);
        for row in unspanned_head(table).skip(1).chain(unspanned_body(table)) {
            output.push_str(&self.table_row("|", &row));
        }
        output
    }

    fn table_row(&mut self, marker: &str, cells: &[Option<&Cell>]) -> String {
        let cells: Vec<_> = cells
            .iter()
            .map(|cell| {
                let text = cell
                    .map(|cell| self.blocks(&cell.blocks))
                    .unwrap_or_default();
                if text.contains('\n') {
                    format!("{marker}((({text})))")
                } else {
                    format!("{marker}{text}")
                }
            })
            .collect();
        cells.join(" ") + "\n"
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
            Inline::Space | Inline::SoftBreak => " ".to_owned(),
            Inline::LineBreak => "\\\\".to_owned(),
            Inline::Emph(children) => self.wrapped("//", children, "//"),
            Inline::Strong(children) => self.wrapped("**", children, "**"),
            Inline::Underline(children) => self.wrapped("__", children, "__"),
            Inline::Strikeout(children) => self.wrapped("--", children, "--"),
            Inline::Superscript(children) => self.wrapped("^^", children, "^^"),
            Inline::Subscript(children) => self.wrapped(",,", children, ",,"),
            Inline::SmallCaps(children) | Inline::Cite(_, children) => self.inlines(children),
            Inline::Span(attr, children) => anchor(attr) + &self.inlines(children),
            Inline::Quoted(kind, children) => {
                let (open, close) = curly_quotes(*kind);
                self.wrapped(&open.to_string(), children, &close.to_string())
            }
            Inline::Code(attr, code) => format!("{}{code}{{{{/code}}}}", code_macro(attr)),
            Inline::Math(_, formula) => format!("{{{{formula}}}}{formula}{{{{/formula}}}}"),
            Inline::RawInline(format, text) if format.eq_ignore_ascii_case("xwiki") => text.clone(),
            Inline::RawInline(_, _) => String::new(),
            Inline::Link(attr, label, target) => {
                if is_uri(&target.url) && is_autolink(label, &target.url) {
                    target.url.clone() + &anchor(attr)
                } else {
                    let label = self.inlines(label);
                    format!("[[{label}>>{}]]{}", target.url, anchor(attr))
                }
            }
            Inline::Image(_, label, target) => {
                let mut options = Vec::new();
                let alt = self.inlines(label);
                if !alt.is_empty() {
                    options.push(format!("alt=\"{alt}\""));
                }
                if !target.title.is_empty() {
                    options.push(format!("title=\"{}\"", target.title));
                }
                let separator = if options.is_empty() { "" } else { "||" };
                format!("[[image:{}{separator}{}]]", target.url, options.join(" "))
            }
            Inline::Note(blocks) => {
                let text = self.blocks(blocks);
                format!("{{{{footnote}}}}{}{{{{/footnote}}}}", text.trim())
            }
        }
    }
}

fn anchor(attr: &Attr) -> String {
    if attr.identifier.is_empty() {
        String::new()
    } else {
        format!("{{{{id name=\"{}\" /}}}}", attr.identifier)
    }
}

fn code_macro(attr: &Attr) -> String {
    match highlighted_language(attr) {
        Some(language) => format!("{{{{code language=\"{language}\"}}}}"),
        None => "{{code}}".to_owned(),
    }
}

/// Protect the escape character itself and the doubled characters that switch
/// formatting on and off.
fn escape(text: &str) -> String {
    ["**", "//", "--", ",,", "^^"]
        .iter()
        .fold(text.replace('~', "~~"), |text, markup| {
            let (first, second) = markup.split_at(1);
            text.replace(markup, &format!("~{first}~{second}"))
        })
}
