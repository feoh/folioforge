//! Native Muse writer for the Text::Amuse and Emacs Muse dialects.

use crate::extensions::Extensions;
use crate::layout::blocks::{
    Dimension, all_rows, breaks_lines, escape_uri, full_rows, list_markers, one_line, row_sections,
    soft_break,
};
use crate::layout::grid::{GridOptions, grid_table_ruled_above};
use crate::layout::{
    Doc, blankline, blanklines, cat, cr, hang, hang_after_space, nest, prefixed, space, text, vcat,
    vsep, width,
};
use crate::math::UnconvertedMath;
use crate::registry::{ArtifactSink, BlockPosition, FormatError, FormatOptions, Writer};
use crate::template;
use crate::tiki::identifiers::{
    IdentifierOptions, IdentifierRegistry, haskell_is_space, is_alpha_num,
};
use crate::writer::WrapMode;
use folio_core::model::{
    Attr, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType,
    QuoteType, Row, Table, Target,
};
use folio_core::resource::ConversionContext;

pub struct MuseWriter;

impl Writer for MuseWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let extensions = Extensions::of_writer("muse", options);
        let mut state = State {
            options,
            amuse: extensions.has("amuse"),
            automatic_identifiers: extensions.has("auto_identifiers"),
            identifier_options: extensions.identifiers(),
            identifiers: IdentifierRegistry::default(),
            notes: Vec::new(),
            written_notes: 0,
            note_position: options.markup.reference_location,
            top_level: true,
            outside_lists: true,
            one_line: false,
            inside_link: false,
            tags: false,
            unconverted_math: UnconvertedMath::default(),
        };
        let variables = template::begin(document, options, &mut state)?;
        let body = state.blocks(&document.blocks);
        state.top_level = false;
        state.outside_lists = false;
        let mut notes = state.note_definitions();
        if !notes.is_empty() {
            notes.push(blankline());
        }
        let has_notes = !notes.is_empty();
        let mut body = vsep([body, notes]);
        let ends_tight = matches!(
            document.blocks.last(),
            Some(Block::Plain(_) | Block::Figure(..))
        );
        if variables.is_some() && !has_notes && ends_tight {
            body.push(blanklines(0));
        }
        state.unconverted_math.warn(context);
        let has_data_template = options
            .template
            .data_dir
            .as_deref()
            .is_some_and(|directory| directory.join("templates/default.muse").is_file())
            || std::env::var_os("PANDOC_DATA_DIRS").is_some_and(|directories| {
                std::env::split_paths(&directories)
                    .any(|directory| directory.join("templates/default.muse").is_file())
            });
        let only_empty_zero_column_tables = matches!(
            document.blocks.as_slice(),
            [Block::Table(table)]
                if table.attr == Attr::empty()
                    && table.caption.short.is_none()
                    && table.caption.long.is_empty()
                    && table.columns.is_empty()
                    && table.head.attr == Attr::empty()
                    && table.head.rows.is_empty()
                    && table.bodies.is_empty()
                    && table.foot.attr == Attr::empty()
                    && table.foot.rows.is_empty()
        );
        let empty_default_table_document = options.standalone
            && only_empty_zero_column_tables
            && body.render(None).trim().is_empty()
            && document.metadata.is_empty()
            && options.template.metadata.is_empty()
            && options.template.variables.fields().keys().all(|name| {
                matches!(
                    name.as_str(),
                    "curdir" | "outputfile" | "pandoc-version" | "sourcefile"
                )
            })
            && options.template.template.is_none()
            && !has_data_template
            && options.template.language.is_none()
            && options.template.in_header.is_empty()
            && options.template.before_body.is_empty()
            && options.template.after_body.is_empty();
        let mut output = template::finish("muse", options, variables, body)?;
        if empty_default_table_document && output.trim().is_empty() {
            output.clear();
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("muse", format!("failed writing output: {error}")))
    }
}

/// Keeps a marker or a space at the start of a line from being read as such.
const GUARD: &str = "<verbatim></verbatim>";

impl template::FragmentWriter for State<'_> {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        Ok(State::inlines(self, inlines))
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let mut content = State::blocks(self, blocks);
        match blocks.last() {
            // A line end that the template cannot take away.
            Some(Block::Table(_) | Block::Figure(..)) => content.push(prefixed("", cr())),
            // It takes the empty lines after it in the template away.
            Some(Block::Plain(_)) => content.push(blanklines(0)),
            _ => {}
        }
        Ok(content)
    }
}

struct State<'a> {
    unconverted_math: UnconvertedMath,
    options: &'a FormatOptions,
    amuse: bool,
    automatic_identifiers: bool,
    identifier_options: IdentifierOptions,
    identifiers: IdentifierRegistry,
    notes: Vec<Vec<Block>>,
    /// How many of the notes are written.
    written_notes: usize,
    note_position: BlockPosition,
    /// Lists must be indented here, and text cannot start one by accident.
    top_level: bool,
    /// Inside lists and notes headings are plain text.
    outside_lists: bool,
    /// Line breaks may not end the line of a heading, term or verse.
    one_line: bool,
    inside_link: bool,
    /// The next formatted inline touches a word and needs tags.
    tags: bool,
}

/// Where an inline is printed.
#[derive(Clone, Copy)]
struct Position {
    line_start: bool,
    after_space: bool,
}

impl State<'_> {
    fn note_definitions(&mut self) -> Doc {
        let position = std::mem::replace(&mut self.note_position, BlockPosition::Document);
        let mut definitions = Vec::new();
        let count = self.notes.len();
        while self.written_notes < count {
            let note = std::mem::take(&mut self.notes[self.written_notes]);
            self.written_notes += 1;
            let index = self.written_notes;
            let marker = format!("[{index}] ");
            let contents = self.blocks(&note);
            definitions.push(hang(marker.len(), marker.as_str(), contents));
        }
        self.note_position = position;
        vsep(definitions)
    }

    fn blocks(&mut self, blocks: &[Block]) -> Doc {
        let mut whole = Doc::default();
        for (index, block) in blocks.iter().enumerate() {
            let previous = index.checked_sub(1).map(|index| &blocks[index]);
            if previous.is_some_and(|previous| {
                would_merge(previous, block) || ordered_lists_differ(previous, block)
            }) {
                whole.push(blanklines(2));
            }
            // Notes stay out of the middle of lists and tables.
            let position = self.note_position;
            if !matches!(
                block,
                Block::BlockQuote(_) | Block::Div(..) | Block::Figure(..)
            ) {
                self.note_position = BlockPosition::Document;
            }
            let mut contents = self.block(block);
            self.note_position = position;
            match self.note_position {
                BlockPosition::Block => {
                    contents = cat![vsep([contents, self.note_definitions()]), blankline()];
                }
                // Even the notes of the heading itself come before it.
                BlockPosition::Section if matches!(block, Block::Header(..)) => {
                    contents = vsep([self.note_definitions(), contents]);
                }
                BlockPosition::Section | BlockPosition::Document => {}
            }
            if !contents.is_empty() {
                if !whole.is_empty() {
                    whole.push(cr());
                }
                whole.push(contents);
            }
        }
        whole
    }

    fn nested_blocks(&mut self, blocks: &[Block], top_level: bool) -> Doc {
        let outer = std::mem::replace(&mut self.top_level, top_level);
        let contents = self.blocks(blocks);
        self.top_level = outer;
        contents
    }

    fn list_blocks(&mut self, blocks: &[Block]) -> Doc {
        let outer = std::mem::replace(&mut self.outside_lists, false);
        let contents = self.nested_blocks(blocks, false).chomp();
        self.outside_lists = outer;
        contents
    }

    /// The contents of a table cell, which keep the space that text ends with.
    fn cell(&mut self, blocks: &[Block]) -> Doc {
        let mut contents = self.list_blocks(blocks);
        if let Some(Block::Plain(inlines) | Block::Para(inlines)) = blocks.last()
            && matches!(inlines.last(), Some(Inline::Space | Inline::SoftBreak))
        {
            contents.push(" ");
        }
        contents
    }

    /// Inlines that must stay on one line.
    fn line(&mut self, inlines: &[Inline]) -> Doc {
        let outer = std::mem::replace(&mut self.one_line, true);
        let contents = self.inlines(inlines).nowrap();
        self.one_line = outer;
        contents
    }

    fn block(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) => self.inlines(inlines),
            Block::Para(inlines) => cat![self.inlines(inlines), blankline()],
            Block::LineBlock(lines) => {
                let lines = lines
                    .iter()
                    .map(|line| cat!["> ", nest(2, self.line(line))])
                    .collect::<Vec<_>>();
                cat![vcat(lines), blankline()]
            }
            Block::CodeBlock(_, code) => cat![
                "<example>",
                cr(),
                text(code),
                cr(),
                "</example>",
                blankline()
            ],
            Block::RawBlock(format, source) => cat![
                blankline(),
                format!("<literal style=\"{format}\">"),
                cr(),
                text(source),
                cr(),
                "</literal>",
                blankline(),
            ],
            Block::BlockQuote(blocks) => cat![
                blankline(),
                "<quote>",
                cr(),
                self.nested_blocks(blocks, self.outside_lists).chomp(),
                cr(),
                "</quote>",
                blankline(),
            ],
            Block::HorizontalRule => cat![blankline(), "----", blankline()],
            Block::Header(level, attr, inlines) => self.header(*level, attr, inlines),
            Block::BulletList(items) => {
                let contents = items.iter().map(|item| self.item("- ", item)).collect();
                self.list(contents)
            }
            Block::OrderedList(attributes, items) => {
                let style = match attributes.style {
                    ListNumberStyle::DefaultStyle | ListNumberStyle::Example => {
                        ListNumberStyle::Decimal
                    }
                    style => style,
                };
                let markers = list_markers(
                    ListAttributes {
                        style,
                        delimiter: ListNumberDelimiter::Period,
                        ..*attributes
                    },
                    items.len(),
                );
                let contents = items
                    .iter()
                    .zip(markers)
                    .map(|(item, marker)| self.item(&format!("{marker} "), item))
                    .collect();
                self.list(contents)
            }
            Block::DefinitionList(items) => {
                let contents = items
                    .iter()
                    .map(|(term, definitions)| self.definition(term, definitions))
                    .collect();
                self.list(contents)
            }
            Block::Div(_, blocks) => line_end_if_empty(self.blocks(blocks)),
            Block::Figure(_, caption, content) => {
                let contents = [self.blocks(content), self.blocks(&caption.long)];
                line_end_if_empty(if contents.iter().all(Doc::is_empty) {
                    Doc::default()
                } else {
                    let [content, caption] = contents;
                    cat![content, cr(), caption]
                })
            },
            Block::Table(table) => self.table(table),
        }
    }

    fn list(&self, items: Vec<Doc>) -> Doc {
        let contents = vcat(items);
        let contents = if self.top_level {
            nest(1, contents)
        } else {
            contents
        };
        cat![contents, blankline()]
    }

    fn item(&mut self, marker: &str, blocks: &[Block]) -> Doc {
        if blocks.is_empty() && marker.trim_end().ends_with('.') {
            return text(marker.trim_end());
        }
        let contents = self.list_blocks(blocks);
        match marker.strip_suffix(". ") {
            Some(number) if !contents.is_empty() => {
                hang_after_space(&format!("{number}."), contents)
            }
            _ => hang(marker.len(), marker, contents),
        }
    }

    fn definition(&mut self, term: &[Inline], definitions: &[Vec<Block>]) -> Doc {
        let outer = std::mem::replace(&mut self.top_level, false);
        let label = self.line(term);
        self.top_level = outer;
        let label = label.render(None);
        let indent = width(&label);
        let mut contents = Vec::new();
        for definition in definitions {
            let body = self.list_blocks(definition);
            contents.push(hang(4, " :: ", body));
        }
        cat![label.as_str(), nest(indent, vcat(contents))]
    }

    fn header(&mut self, level: i64, attr: &Attr, inlines: &[Inline]) -> Doc {
        let contents = self.line(&one_line(inlines));
        let automatic = self.identifiers.register(
            IdentifierOptions {
                auto: true,
                ..self.identifier_options
            },
            inlines,
        );
        let mut whole = blankline();
        let name = &attr.identifier;
        if !name.is_empty() && !(self.automatic_identifiers && *name == automatic) {
            whole.push(format!("#{name}"));
            whole.push(cr());
        }
        if !self.outside_lists {
            return cat![whole, contents, blankline()];
        }
        let stars = "*".repeat(usize::try_from(level).unwrap_or(0).min(512));
        cat![whole, stars, " ", contents, blankline()]
    }

    fn table(&mut self, table: &Table) -> Doc {
        if table.columns.is_empty() {
            return vcat(all_rows(table).map(|_| text("|  |")));
        }
        let simple = table.columns.len() > 1
            && table
                .columns
                .iter()
                .all(|column| column.width.is_none_or(|width| width == 0.0))
            // A cell that the spans leave no column for is not printed.
            && row_sections(table).into_iter().all(|rows| {
                full_rows(table.columns.len(), rows)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .all(|cell| match cell.blocks.as_slice() {
                        [] => true,
                        [Block::Plain(inlines) | Block::Para(inlines)] => !breaks_lines(inlines),
                        _ => false,
                    })
            });
        let caption = if simple {
            self.table_caption(&table.caption.long)
        } else {
            Doc::default()
        };
        let contents = if simple {
            self.simple_table(table)
        } else {
            let options = GridOptions {
                columns: self.options.columns,
                unwrapped: self.options.wrap == WrapMode::None,
                alignment_marks: true,
            };
            grid_table_ruled_above(table, &options, &mut |blocks| self.cell(blocks))
        };
        let caption = if caption.is_empty() {
            caption
        } else {
            {
                let indent = usize::from(self.outside_lists);
                cat![cr(), nest(indent, cat!["|+ ", caption, " +|"])]
            }
        };
        let end = if simple { blankline() } else { cr() };
        cat![contents, caption, end]
    }

    fn table_caption(&mut self, blocks: &[Block]) -> Doc {
        let inlines = crate::wiki::blocks_to_inlines(blocks);
        if inlines.is_empty() {
            return Doc::default();
        }
        self.inlines(&inlines).chomp()
    }

    fn simple_table(&mut self, table: &Table) -> Doc {
        let has_head = table
            .head
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .any(|cell| !cell.blocks.is_empty());
        let sections = row_sections(table);
        let (head, body) = sections.split_at(1);
        let columns = table.columns.len();
        let mut rows = if has_head {
            self.simple_rows(head, columns)
        } else {
            Vec::new()
        };
        // Pandoc lays the body out once to measure it and once to print it,
        // which numbers its notes twice.
        self.simple_rows(body, columns);
        rows.extend(self.simple_rows(body, columns));
        let widths: Vec<usize> = (0..table.columns.len())
            .map(|column| {
                rows.iter()
                    .flat_map(|row| row[column].split('\n').map(width))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let mut lines = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            let separator = match (has_head, index) {
                (true, 0) => " || ",
                (true, _) => " |  ",
                (false, _) => " | ",
            };
            // Further lines of a cell go below its first.
            let height = row.iter().map(|cell| cell.split('\n').count()).max();
            for index in 0..height.unwrap_or(1) {
                let mut line = String::from(if self.outside_lists { " " } else { "" });
                for (column, (cell, size)) in row.iter().zip(&widths).enumerate() {
                    if column > 0 {
                        line.push_str(&if index == 0 {
                            separator.to_owned()
                        } else {
                            " ".repeat(separator.len())
                        });
                    }
                    let part = cell.split('\n').nth(index).unwrap_or_default();
                    if column + 1 < row.len() {
                        line.push_str(part);
                        line.push_str(&" ".repeat(size - width(part)));
                    } else {
                        line.push_str(part.trim_end());
                    }
                }
                lines.push(text(&line));
            }
        }
        vcat(lines)
    }

    fn simple_rows(&mut self, sections: &[&[Row]], columns: usize) -> Vec<Vec<String>> {
        let mut rows = Vec::new();
        for section in sections {
            let mut occupied = vec![0; columns];
            rows.extend(
                section
                    .iter()
                    .map(|row| self.simple_row(row, &mut occupied)),
            );
        }
        rows
    }

    fn simple_row(&mut self, row: &Row, occupied: &mut [usize]) -> Vec<String> {
        let outer = std::mem::replace(&mut self.top_level, false);
        let mut cells = vec![String::new(); occupied.len()];
        let mut column = 0;
        let mut source = row.cells.iter();
        while column < occupied.len() {
            if occupied[column] > 0 {
                occupied[column] -= 1;
                column += 1;
                continue;
            }
            let Some(cell) = source.next() else { break };
            cells[column] = self.cell(&cell.blocks).render(None);
            let span = usize::try_from(cell.column_span).unwrap_or(1).max(1);
            let row_span = usize::try_from(cell.row_span).unwrap_or(1).max(1);
            let end = column.saturating_add(span).min(occupied.len());
            if row_span > 1 {
                occupied[column..end].fill(row_span - 1);
            }
            column = end;
        }
        self.top_level = outer;
        cells
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        let mut prepared = Vec::new();
        self.prepare_all(inlines, &mut prepared);
        let merged = merge(prepared);
        if merged.is_empty() {
            return text(GUARD);
        }
        let start = Position {
            line_start: true,
            after_space: !self.top_level,
        };
        self.prepared(&merged, start)
    }

    fn prepare_all(&self, inlines: &[Inline], out: &mut Vec<Inline>) {
        for (index, inline) in inlines.iter().enumerate() {
            if matches!(inline, Inline::Space | Inline::SoftBreak)
                && matches!(inlines.get(index + 1), Some(Inline::Note(_)))
            {
                out.push(Inline::Str(" ".into()));
            } else {
                self.prepare(inline, out);
            }
        }
    }

    /// Expand mathematics, which Muse can only approximate with formatting.
    fn prepare(&self, inline: &Inline, out: &mut Vec<Inline>) {
        match inline {
            Inline::Cite(_, inner) => self.prepare_all(inner, out),
            Inline::Math(kind, source) => match crate::texmath::tex_to_inlines(source) {
                Ok(inlines) => {
                    out.extend(inlines);
                }
                Err(reason) => {
                    self.unconverted_math.record(source, reason);
                    let mark = if *kind == MathType::DisplayMath {
                        "$$"
                    } else {
                        "$"
                    };
                    out.push(Inline::Str(format!("{mark}{source}{mark}")));
                }
            },
            other => out.push(other.clone()),
        }
    }

    fn prepared(&mut self, inlines: &[Inline], start: Position) -> Doc {
        let mut whole = Doc::default();
        let mut position = start;
        let mut previous_ends_in_word = false;
        for (index, inline) in inlines.iter().enumerate() {
            let after = inlines.get(index + 1);
            if position.line_start && needs_guard(inline, position.after_space) {
                whole.push(GUARD);
            }
            self.tags = previous_ends_in_word || after.is_some_and(starts_word);
            let tagged_style = match inline {
                Inline::Emph(inner) | Inline::Strong(inner) | Inline::SmallCaps(inner) => {
                    Self::marked_uses_tags(inner, self.tags)
                }
                _ => false,
            };
            whole.push(self.inline(inline));
            previous_ends_in_word = if tagged_style {
                false
            } else {
                ends_in_word(inline)
            };
            let breaks = matches!(inline, Inline::LineBreak)
                || (*inline == Inline::SoftBreak && self.options.wrap == WrapMode::Preserve);
            position = Position {
                line_start: breaks,
                after_space: *inline == Inline::Space || (!self.top_level && breaks),
            };
        }
        whole
    }

    fn tagged(&mut self, open: &str, inner: &[Inline], close: &str) -> Doc {
        self.tags = false;
        let contents = self.nested_inlines(inner);
        cat![open, contents, close]
    }

    fn nested_inlines(&mut self, inner: &[Inline]) -> Doc {
        let outer = std::mem::replace(&mut self.top_level, true);
        let mut prepared = Vec::new();
        self.prepare_all(inner, &mut prepared);
        let start = Position {
            line_start: false,
            after_space: false,
        };
        let contents = self.prepared(&merge(prepared), start);
        self.top_level = outer;
        contents
    }

    /// Emphasis marks work only around words, not inside them.
    fn marked(&mut self, mark: &str, tag: &str, inner: &[Inline]) -> Doc {
        if Self::marked_uses_tags(inner, self.tags) {
            self.tagged(&format!("<{tag}>"), inner, &format!("</{tag}>"))
        } else {
            self.tagged(mark, inner, mark)
        }
    }

    fn marked_uses_tags(inner: &[Inline], tags: bool) -> bool {
        let starts_at_edge = |inline: Option<&Inline>| {
            inline.is_none_or(|inline| match inline {
                Inline::Space | Inline::SoftBreak => true,
                Inline::Str(text) => text.starts_with(haskell_is_space),
                _ => false,
            })
        };
        let ends_at_edge = |inline: Option<&Inline>| {
            inline.is_none_or(|inline| match inline {
                Inline::Space | Inline::SoftBreak => true,
                Inline::Str(text) => text.ends_with(haskell_is_space),
                _ => false,
            })
        };
        // Empty texts are nothing, so contents of nothing else have no edge.
        let is_empty = |inline: &&Inline| matches!(inline, Inline::Str(text) if text.is_empty());
        let mut written = inner.iter().filter(|inline| !is_empty(inline));
        let first = written.next();
        tags || starts_at_edge(first) || ends_at_edge(written.next_back().or(first))
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(source) => {
                let source = &source.replace('\n', " ");
                if needs_verbatim(source, self.inside_link) {
                    let source = source.replace("</verbatim>", "<</verbatim><verbatim>/verbatim>");
                    text(&format!("<verbatim>{source}</verbatim>"))
                } else {
                    text(source)
                }
            }
            Inline::Space => space(),
            Inline::SoftBreak => soft_break(self.options),
            Inline::LineBreak if self.one_line => text("<br>"),
            Inline::LineBreak => cat!["<br>", cr()],
            Inline::Emph(inner) | Inline::SmallCaps(inner) => self.marked("*", "em", inner),
            Inline::Strong(inner) => self.marked("**", "strong", inner),
            Inline::Underline(inner) => {
                if self.amuse {
                    self.tagged("_", inner, "_")
                } else {
                    self.tagged("<em>", inner, "</em>")
                }
            }
            Inline::Strikeout(inner) => self.tagged("<del>", inner, "</del>"),
            Inline::Superscript(inner) => self.tagged("<sup>", inner, "</sup>"),
            Inline::Subscript(inner) => self.tagged("<sub>", inner, "</sub>"),
            Inline::Quoted(kind, inner) => {
                let (open, close) = match kind {
                    QuoteType::SingleQuote => ("‘", "’"),
                    QuoteType::DoubleQuote => ("“", "”"),
                };
                self.tagged(open, inner, close)
            }
            Inline::Code(_, code) => {
                let plain = !self.tags
                    && !code.is_empty()
                    && !code.contains('=')
                    && !code.starts_with(haskell_is_space)
                    && !code.ends_with(haskell_is_space);
                if plain {
                    text(&format!("={code}="))
                } else {
                    let code = code.replace("</code>", "<</code><code>/code>");
                    text(&format!("<code>{code}</code>"))
                }
            }
            Inline::Math(..) | Inline::Cite(..) => Doc::default(),
            Inline::RawInline(format, source) => {
                text(&format!("<literal style=\"{format}\">{source}</literal>"))
            }
            Inline::Link(_, inner, target) => self.link(inner, target),
            Inline::Image(attr, alt, target) => self.image(attr, alt, target),
            Inline::Note(blocks) => {
                self.notes.push(blocks.clone());
                text(&format!("[{}]", self.notes.len()))
            }
            Inline::Span(attr, inner) => {
                let mut whole = Doc::default();
                if !attr.identifier.is_empty() {
                    whole.push(format!("#{}", attr.identifier));
                    whole.push(space());
                    if inner.is_empty() {
                        return whole;
                    }
                }
                let direction = attr.key_values.iter().find(|(name, _)| name == "dir");
                let marks = match direction.map(|(_, value)| value.as_str()) {
                    Some("rtl") => Some(("<<<", ">>>")),
                    Some("ltr") => Some((">>>", "<<<")),
                    _ => None,
                };
                if let Some((open, close)) = marks {
                    whole.push(cat![open, self.inlines(inner), close]);
                    return whole;
                }
                let open = match attr.classes.first() {
                    Some(class) => format!("<class name=\"{class}\">"),
                    None => "<class>".to_owned(),
                };
                whole.push(self.tagged(&open, inner, "</class>"));
                whole
            }
        }
    }

    fn link(&mut self, inner: &[Inline], target: &Target) -> Doc {
        let address = target.url.replace(']', "%5D");
        let prefix = if is_image_name(&target.url) {
            "URL:"
        } else {
            ""
        };
        if let [Inline::Str(label)] = inner
            && escape_uri(label) == target.url
        {
            return text(&format!("[[{prefix}{}]]", label.replace(']', "%5D")));
        }
        let outer = std::mem::replace(&mut self.inside_link, true);
        self.tags = false;
        let label = self.nested_inlines(inner);
        self.inside_link = outer;
        cat![format!("[[{prefix}{address}]["), label, "]]"]
    }

    fn image(&mut self, attr: &Attr, alt: &[Inline], target: &Target) -> Doc {
        let image_title = target.title.strip_prefix("fig:").unwrap_or(&target.title);
        let label = if image_title.is_empty() {
            let outer = std::mem::replace(&mut self.inside_link, true);
            let label = self.nested_inlines(alt);
            self.inside_link = outer;
            label
        } else {
            text(&if needs_verbatim(image_title, true) {
                format!("<verbatim>{image_title}</verbatim>")
            } else {
                image_title.to_owned()
            })
        };
        let mut options = Vec::new();
        if let Some(percent) = attr
            .key_values
            .iter()
            .find(|(key, _)| self.amuse && key == "width")
            .and_then(|(_, value)| Dimension::parse(value))
            .and_then(Dimension::percent)
        {
            options.push((percent.round() as i64).to_string());
        }
        for (class, marker) in [("align-left", "l"), ("align-right", "r")] {
            if attr.classes.iter().any(|value| value == class) {
                options.push(marker.to_owned());
            }
        }
        let options = if options.is_empty() {
            String::new()
        } else {
            format!(" {}", options.join(" "))
        };
        let address = target.url.replace(']', "%5D");
        let mut whole = text(&format!("[[{address}{options}]"));
        if !image_title.is_empty() || !alt.is_empty() {
            whole.push(cat!["[", label, "]"]);
        }
        whole.push("]");
        whole
    }
}

fn muse_list_style(style: ListNumberStyle) -> ListNumberStyle {
    match style {
        ListNumberStyle::DefaultStyle => ListNumberStyle::Decimal,
        style => style,
    }
}

fn ordered_lists_differ(previous: &Block, block: &Block) -> bool {
    match (previous, block) {
        (Block::OrderedList(first, _), Block::OrderedList(second, _)) => {
            first.style != second.style
                && muse_list_style(first.style) == muse_list_style(second.style)
        }
        _ => false,
    }
}

/// Whether a reader would join the two blocks into one list.
fn would_merge(previous: &Block, block: &Block) -> bool {
    match (previous, block) {
        (Block::BulletList(_), Block::BulletList(_))
        | (Block::DefinitionList(_), Block::DefinitionList(_)) => true,
        (Block::OrderedList(first, _), Block::OrderedList(second, _)) => {
            first.style == second.style
        }
        _ => false,
    }
}

fn is_image_name(target: &str) -> bool {
    target.rsplit_once('.').is_some_and(|(_, extension)| {
        matches!(
            extension,
            "eps" | "gif" | "jpg" | "jpeg" | "pbm" | "png" | "tiff" | "xbm" | "xpm"
        )
    })
}

/// Join neighbours of the same kind, whose marks would otherwise touch.
fn merge(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut result: Vec<Inline> = Vec::with_capacity(inlines.len());
    for inline in inlines {
        match (result.last_mut(), inline) {
            (_, Inline::Str(text)) if text.is_empty() => {}
            (Some(Inline::Str(first)), Inline::Str(second)) => first.push_str(&second),
            (Some(Inline::Emph(first)), Inline::Emph(second))
            | (Some(Inline::Strong(first)), Inline::Strong(second))
            | (Some(Inline::SmallCaps(first)), Inline::SmallCaps(second)) => {
                if empty_marked_content(first) {
                    *first = second;
                } else if !empty_marked_content(&second) {
                    first.extend(second);
                }
            }
            (Some(Inline::Strikeout(first)), Inline::Strikeout(second))
            | (Some(Inline::Superscript(first)), Inline::Superscript(second))
            | (Some(Inline::Subscript(first)), Inline::Subscript(second)) => first.extend(second),
            (Some(Inline::Code(_, first)), Inline::Code(_, second)) => first.push_str(&second),
            (Some(Inline::RawInline(format, first)), Inline::RawInline(other, second))
                if format.eq_ignore_ascii_case(&other) =>
            {
                first.push_str(&second);
            }
            (_, inline) => result.push(inline),
        }
    }
    result
}

fn empty_marked_content(inlines: &[Inline]) -> bool {
    inlines
        .iter()
        .all(|inline| matches!(inline, Inline::Str(text) if text.is_empty()))
}

/// Blocks around nothing still end the line, and at the start of a document that
/// takes the empty line of the template away.
fn line_end_if_empty(contents: Doc) -> Doc {
    if contents.is_empty() {
        blanklines(0)
    } else {
        contents
    }
}

fn starts_word(inline: &Inline) -> bool {
    match inline {
        Inline::Str(text) => {
            text.chars().next().is_some_and(is_alpha_num) || needs_verbatim(text, false)
        }
        _ => false,
    }
}

fn ends_in_word(inline: &Inline) -> bool {
    match inline {
        Inline::Str(text) => {
            !needs_verbatim(text, false) && text.chars().next_back().is_some_and(is_alpha_num)
        }
        Inline::Emph(inner) | Inline::Strong(inner) => ends_in_word_content(inner),
        Inline::Underline(_) | Inline::SmallCaps(_) => true,
        _ => false,
    }
}

fn ends_in_word_content(inlines: &[Inline]) -> bool {
    !inlines.is_empty()
        && inlines.last().is_none_or(|last| match last {
            Inline::Space | Inline::SoftBreak => false,
            Inline::Str(text) => !text.chars().next_back().is_some_and(haskell_is_space),
            _ => true,
        })
}

fn needs_guard(inline: &Inline, after_space: bool) -> bool {
    match inline {
        Inline::Space | Inline::SoftBreak => true,
        Inline::Str(text) => {
            text.starts_with(haskell_is_space)
                || text == ">"
                || (text.starts_with("----") && text.chars().all(|ch| ch == '-'))
                || (text == ";" && !after_space)
                || (after_space && (text == "-" || starts_with_marker(text)))
        }
        _ => false,
    }
}

/// A number or letters followed by a period and nothing or a space.
fn starts_with_marker(source: &str) -> bool {
    let kinds: [fn(&char) -> bool; 3] = [
        char::is_ascii_digit,
        char::is_ascii_lowercase,
        char::is_ascii_uppercase,
    ];
    kinds.iter().any(|kind| {
        let rest = source.trim_start_matches(|ch: char| kind(&ch));
        rest.strip_prefix('.')
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(haskell_is_space))
    })
}

fn needs_verbatim(source: &str, inside_link: bool) -> bool {
    source.contains(['#', '*', '<', '=', '|'])
        || ["::", "~~", "[["].iter().any(|mark| source.contains(mark))
        || (inside_link && source.contains(']'))
        || has_note_mark(source)
}

/// Whether the text holds a reference to a note such as `[1]`.
fn has_note_mark(source: &str) -> bool {
    source.match_indices(['[', '{']).any(|(start, open)| {
        let close = if open == "[" { ']' } else { '}' };
        source[start + 1..]
            .split_once(close)
            .is_some_and(|(label, _)| {
                label.starts_with(|ch: char| ('1'..='9').contains(&ch))
                    && label.chars().all(|ch| ch.is_ascii_digit())
            })
    })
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
        assert_eq!(classic.main, b"<em>underlined</em>\n");
    }
}
