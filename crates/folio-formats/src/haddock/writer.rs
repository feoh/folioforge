//! Native writer for Haddock documentation markup.

use crate::layout::blocks::{
    all_rows, escape_uri, is_uri, list_markers, soft_break, stringify, wrap_columns,
};
use crate::layout::grid::{GridOptions, grid_table};
use crate::layout::{Doc, blankline, cat, cr, hang, nest, prefixed, space, text, vcat, vsep};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template;
use crate::writer::WrapMode;
use folio_core::model::{
    Attr, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType,
    QuoteType, Table, Target,
};
use folio_core::resource::ConversionContext;

pub struct HaddockWriter;

impl Writer for HaddockWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut state = State {
            options,
            notes: Vec::new(),
        };
        let body = state.blocks(&document.blocks);
        let mut notes = state.note_definitions();
        if !notes.is_empty() {
            notes.push(blankline());
        }
        // Notes in metadata only take the next numbers.
        let variables = template::begin(document, options, &mut state)?;
        let body = vsep([body, notes]);
        let output = if variables.is_some() {
            template::finish("haddock", options, variables, body)?
        } else {
            // Code without text can leave an empty line at the end.
            let mut output = body.render(wrap_columns(options));
            if !output.ends_with('\n') {
                output.push('\n');
            }
            output
        };
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("haddock", format!("failed writing output: {error}")))
    }
}

struct State<'a> {
    options: &'a FormatOptions,
    notes: Vec<Vec<Block>>,
}
template::fragment_writer!(State<'_>);

impl State<'_> {
    /// Notes are gathered in a numbered list under an anchor.
    fn note_definitions(&mut self) -> Doc {
        let mut items = Vec::new();
        let mut empty_notes = Vec::new();
        let mut compact = true;
        while items.len() < self.notes.len() {
            let note = std::mem::take(&mut self.notes[items.len()]);
            let empty = note.is_empty();
            compact &=
                empty || list_is_tight(std::slice::from_ref(&note)) && blocks_end_in_line(&note);
            let marker = format!("{}.", items.len() + 1);
            let contents = self.blocks(&note);
            items.push(hang(self.tab_stop(), self.list_marker(&marker), contents));
            empty_notes.push(empty);
        }
        if items.is_empty() {
            Doc::default()
        } else {
            let items = if compact {
                let mut joined = Doc::default();
                for (index, item) in items.into_iter().enumerate() {
                    if index > 0 {
                        joined.push(if empty_notes[index - 1] {
                            blankline()
                        } else {
                            cr()
                        });
                    }
                    joined.push(item);
                }
                joined
            } else {
                vsep(items)
            };
            cat!["#notes#", blankline(), items]
        }
    }

    fn blocks(&mut self, blocks: &[Block]) -> Doc {
        vcat(blocks.iter().map(|block| self.block(block)))
    }

    fn block(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) => cat![self.inlines(inlines), cr()],
            Block::Para(inlines) => cat![self.inlines(inlines), blankline()],
            Block::LineBlock(lines) => {
                let lines = lines.iter().map(|line| self.inlines(line));
                cat![vcat(lines), blankline()]
            }
            Block::RawBlock(format, source) => {
                if format.eq_ignore_ascii_case("haddock") {
                    cat![text(source), cr()]
                } else {
                    Doc::default()
                }
            }
            Block::HorizontalRule => {
                cat![blankline(), "_".repeat(self.options.columns), blankline()]
            }
            Block::Header(level, attr, inlines) => {
                let marks = "=".repeat(usize::try_from(*level).unwrap_or(0).min(512));
                let mut whole = cat![marks, " ", self.inlines(inlines).nowrap(), cr()];
                if !attr.identifier.is_empty() {
                    whole.push(format!("#{}#", attr.identifier));
                }
                cat![whole, blankline()]
            }
            Block::CodeBlock(_, code) => cat![prefixed("> ", text(code)), blankline()],
            Block::BlockQuote(blocks) => self.blocks(blocks),
            Block::Div(_, blocks) => cat![self.blocks(blocks), blankline()],
            Block::BulletList(items) => {
                let marker = format!("-{}", " ".repeat(self.tab_stop().saturating_sub(1).max(1)));
                let contents = items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        self.item(
                            &marker,
                            item,
                            items.get(index + 1).is_some_and(Vec::is_empty),
                        )
                    })
                    .collect();
                finish_list(contents, list_is_tight(items))
            }
            Block::OrderedList(attributes, items) => {
                let markers = list_markers(plain_style(*attributes), items.len());
                let contents = items
                    .iter()
                    .zip(markers)
                    .enumerate()
                    .map(|(index, (item, marker))| {
                        self.item(
                            &self.list_marker(&marker),
                            item,
                            items.get(index + 1).is_some_and(Vec::is_empty),
                        )
                    })
                    .collect();
                finish_list(contents, list_is_tight(items))
            }
            Block::DefinitionList(items) => {
                let mut contents = Vec::new();
                for (term, definitions) in items {
                    let label = self.inlines(term).nowrap();
                    let tight = list_is_tight(definitions);
                    let mut definition = Vec::new();
                    for blocks in definitions {
                        let contents = self.blocks(blocks);
                        definition.push(if tight { contents.chomp() } else { contents });
                    }
                    let definition = if tight {
                        vcat(definition)
                    } else {
                        vsep(definition)
                    };
                    let term_break = if !tight
                        && definitions.len() > 1
                        && definitions.first().is_some_and(Vec::is_empty)
                    {
                        blankline()
                    } else {
                        cr()
                    };
                    contents.push(cat![
                        "[",
                        label,
                        "]",
                        term_break,
                        nest(4, definition),
                        if tight { cr() } else { blankline() },
                    ]);
                }
                cat![vcat(contents), blankline()]
            }
            Block::Figure(_, caption, content) => {
                let contents = self.blocks(content);
                cat![contents, cr(), self.blocks(&caption.long), blankline()]
            }
            Block::Table(table) => self.table(table),
        }
    }

    fn tab_stop(&self) -> usize {
        let widest = crate::writer::MAX_TAB_STOP;
        self.options.tab_stop.unwrap_or(4).min(widest)
    }

    /// The marker of an ordered list item with the space after it.
    fn list_marker(&self, marker: &str) -> String {
        let width = self.tab_stop().saturating_sub(1).max(3);
        format!("{marker:width$} ")
    }

    fn item(&mut self, marker: &str, blocks: &[Block], next_item_is_empty: bool) -> Doc {
        let contents = hang(self.tab_stop(), marker, self.blocks(blocks));
        if next_item_is_empty && ends_with_definition_list(blocks) {
            cat![contents, blankline()]
        } else if blocks_end_in_line(blocks) {
            cat![contents, cr()]
        } else {
            cat![contents, blankline()]
        }
    }

    fn table(&mut self, table: &Table) -> Doc {
        let caption = self.blocks(&table.caption.long);
        if table.columns.is_empty() {
            let rows = all_rows(table).map(|_| text("|  |"));
            return cat![vcat(rows), blankline(), caption, blankline()];
        }
        let options = GridOptions {
            columns: self.options.columns,
            unwrapped: self.options.wrap == WrapMode::None,
            alignment_marks: true,
        };
        let contents = grid_table(table, &options, &mut |blocks| self.blocks(blocks));
        cat![contents, blankline(), caption, blankline()]
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        let mut whole = Doc::default();
        for (index, inline) in inlines.iter().enumerate() {
            let before = index
                .checked_sub(1)
                .and_then(|index| match &inlines[index] {
                    Inline::Str(text) => text.chars().last(),
                    _ => None,
                });
            let after = inlines.get(index + 1).and_then(|inline| match inline {
                Inline::Str(text) => text.chars().next(),
                _ => None,
            });
            if *inline == Inline::Space
                && before.is_some_and(|ch| unicode_width::UnicodeWidthChar::width(ch) == Some(0))
                && after.is_some_and(|ch| unicode_width::UnicodeWidthChar::width(ch) > Some(0))
            {
                whole.push(text(" "));
            } else {
                whole.push(self.inline(inline));
            }
        }
        whole
    }

    fn enclosed(&mut self, open: &str, inner: &[Inline], close: &str) -> Doc {
        cat![open, self.inlines(inner), close]
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(source) => text(&escape(source)),
            Inline::Space => space(),
            Inline::SoftBreak => soft_break(self.options),
            Inline::LineBreak => cr(),
            Inline::Emph(inner) | Inline::Underline(inner) => self.enclosed("/", inner, "/"),
            Inline::Strong(inner) => self.enclosed("__", inner, "__"),
            Inline::Strikeout(inner) => self.enclosed("~~", inner, "~~"),
            Inline::Superscript(inner)
            | Inline::Subscript(inner)
            | Inline::SmallCaps(inner)
            | Inline::Cite(_, inner) => self.inlines(inner),
            Inline::Quoted(QuoteType::SingleQuote, inner) => self.enclosed("‘", inner, "’"),
            Inline::Quoted(QuoteType::DoubleQuote, inner) => self.enclosed("“", inner, "”"),
            Inline::Code(_, code) => text(&format!("@{}@", escape(code))),
            Inline::Math(MathType::InlineMath, source) => text(&format!("\\({source}\\)")),
            Inline::Math(MathType::DisplayMath, source) => {
                cat![cr(), format!("\\[{source}\\]"), cr()]
            }
            Inline::RawInline(format, source) => {
                if format.eq_ignore_ascii_case("haddock") {
                    text(source)
                } else {
                    Doc::default()
                }
            }
            Inline::Link(_, inner, target) => link(inner, target),
            Inline::Image(_, alt, target) => cat!["<", link(alt, target), ">"],
            Inline::Note(blocks) => {
                self.notes.push(blocks.clone());
                text(&format!(
                    "<#notes [{}{}]>",
                    self.options.identifier_prefix,
                    self.notes.len()
                ))
            }
            Inline::Span(attr, inner) => {
                if *attr != Attr::empty() && !attr.identifier.is_empty() && inner.is_empty() {
                    text(&format!("#{}#", attr.identifier))
                } else {
                    self.inlines(inner)
                }
            }
        }
    }
}

/// Labels are plain text: Haddock does not read markup in them.
fn link(inner: &[Inline], target: &Target) -> Doc {
    if let [Inline::Str(label)] = inner
        && is_uri(&target.url)
        && escape_uri(label) == target.url
    {
        return text(&format!("<{}>", target.url));
    }
    text(&format!("<{} {}>", target.url, escape(&stringify(inner))))
}

fn plain_style(attributes: ListAttributes) -> ListAttributes {
    ListAttributes {
        style: ListNumberStyle::Decimal,
        delimiter: match attributes.delimiter {
            ListNumberDelimiter::DefaultDelim => ListNumberDelimiter::Period,
            delimiter => delimiter,
        },
        ..attributes
    }
}

fn list_is_tight(items: &[Vec<Block>]) -> bool {
    items.iter().all(|item| match item.first() {
        None | Some(Block::Plain(_)) => true,
        Some(Block::BulletList(inner)) | Some(Block::OrderedList(_, inner)) => {
            item.len() == 1 && list_is_tight(inner)
        }
        _ => false,
    })
}

fn finish_list(items: Vec<Doc>, tight: bool) -> Doc {
    let contents = if tight { vcat(items) } else { vsep(items) };
    cat![contents, blankline()]
}

fn blocks_end_in_line(blocks: &[Block]) -> bool {
    match blocks.last() {
        Some(Block::Plain(_)) => true,
        Some(Block::BulletList(items) | Block::OrderedList(_, items)) => {
            items.last().is_none_or(|item| blocks_end_in_line(item))
        }
        Some(Block::DefinitionList(items)) => items
            .last()
            .and_then(|(_, definitions)| definitions.last())
            .is_some_and(|definition| blocks_end_in_line(definition)),
        _ => false,
    }
}

/// Text before the definition list makes the item end in a line.
fn ends_with_definition_list(blocks: &[Block]) -> bool {
    matches!(blocks.last(), Some(Block::DefinitionList(_)))
        && !matches!(blocks.first(), Some(Block::Plain(_)))
}

fn escape(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    for ch in source.chars() {
        if matches!(ch, '\\' | '/' | '\'' | '`' | '"' | '@' | '<') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_that_start_markup_are_escaped() {
        assert_eq!(escape("a/b <c>"), "a\\/b \\<c>");
    }
}
