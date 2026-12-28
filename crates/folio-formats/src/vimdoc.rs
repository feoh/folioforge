//! Native writer for Vim help files.
//!
//! Headings become tagged sections, and code is delimited with Vim's
//! help-file example markers. Text formatting has no counterpart and is
//! dropped.

use crate::layout::Justify;
use crate::layout::blocks::{stringify, wrap_columns};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template::{self, TemplateContext};
use crate::tex_layout::{Doc, concat, join, stack};
use crate::writer::{OrderedListCounter, WrapMode};
use folio_core::model::{
    Alignment, Attr, Block, Cell, Document, Inline, ListAttributes, ListNumberStyle, MetaValue,
    QuoteType, Row, Table,
};
use folio_core::resource::ConversionContext;

pub struct VimdocWriter;

impl Writer for VimdocWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut renderer = Renderer {
            wrap: options.wrap,
            columns: options.columns,
            prefix: match document.metadata.get("vimdoc-prefix") {
                Some(MetaValue::String(prefix)) => format!("{prefix}-"),
                Some(MetaValue::Inlines(prefix)) => format!("{}-", stringify(prefix)),
                _ => String::new(),
            },
            notes: Vec::new(),
        };
        let mut variables = template::begin(document, options, &mut renderer)?;
        let mut body = renderer.blocks(&document.blocks);
        if let Some(variables) = &mut variables {
            // The notes of the title are numbered once more after the text, but not written.
            let notes = renderer.notes.len();
            renderer.define_variables(variables, document, options);
            renderer.notes.truncate(notes);
        }
        body = body.above_blank(renderer.note_section());
        // Lines are wrapped whatever the option says.
        let wrapped = FormatOptions {
            wrap: WrapMode::Auto,
            ..options.clone()
        };
        let output = match variables {
            // Breaks before the first block merge with those of the template.
            Some(variables) => {
                if body.is_empty() {
                    body.push(Doc::blank());
                }
                template::fill("vimdoc", &wrapped, variables, body)?
            }
            None => {
                let trailing_empty_table = document.blocks.len() > 1
                    && matches!(document.blocks.last(), Some(Block::Table(table))
                        if table.columns.is_empty()
                            && table.caption.short.is_none()
                            && table.caption.long.is_empty()
                            && table.head.rows.is_empty()
                            && table.bodies.iter().all(|body| {
                                body.intermediate_head.is_empty() && body.body_rows.is_empty()
                            })
                            && table.foot.rows.is_empty());
                let body = crate::layout::Doc::from(body).render(wrap_columns(&wrapped));
                let mut output =
                    template::finish_text("vimdoc", options, None, &body, Default::default())?;
                if trailing_empty_table {
                    output.push('\n');
                }
                output
            }
        };
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("vimdoc", format!("failed writing output: {error}")))
    }
}

/// Vim hides the marks around a tag, which may therefore end further right.
const HIDDEN_MARKS: usize = 2;

impl template::FragmentWriter for Renderer {
    fn keeps_last_space(&self) -> bool {
        true
    }
    fn inlines(&mut self, inlines: &[Inline]) -> Result<crate::layout::Doc, FormatError> {
        Ok(Renderer::inlines(self, inlines).into())
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<crate::layout::Doc, FormatError> {
        Ok(Renderer::blocks(self, blocks).into())
    }
}

struct Renderer {
    wrap: WrapMode,
    columns: usize,
    /// Put before the identifiers of headings.
    prefix: String,
    /// Each note with its number, in the order they were finished.
    notes: Vec<(usize, Doc)>,
}

impl Renderer {
    fn define_variables(
        &mut self,
        variables: &mut TemplateContext,
        document: &Document,
        options: &FormatOptions,
    ) {
        let columns = self.columns;
        let line = |justify: Justify, content: crate::layout::Doc| {
            crate::layout::rect(justify, columns, &content)
        };
        let title = self.inlines(&template::line_field(document, "title"));
        let title = crate::layout::Doc::from(title);
        let mut authors = crate::layout::Doc::default();
        for author in template::authors(document) {
            if authors.is_empty() {
                authors.push("by");
                authors.push(crate::layout::space());
            } else {
                authors.push(", ");
            }
            authors.push(self.inlines(&author));
        }
        if !(title.is_empty() && authors.is_empty()) {
            let has_authors = !authors.is_empty();
            let title = crate::layout::hsep([title, authors]);
            let title_columns = if has_authors
                && matches!(
                    document.metadata.get("abstract"),
                    Some(MetaValue::Inlines(_))
                ) {
                let footnote_markers = title.render(None).matches("|footnote").count();
                columns.saturating_sub(footnote_markers.max(1)).max(1)
            } else {
                columns
            };
            let wrapped = crate::layout::text(&title.render(Some(title_columns)));
            let centered = line(Justify::Center, wrapped).render(None);
            variables.define("combined-title", crate::layout::text(&centered));
        }
        let reminder = template::words("Type |gO| to see the table of contents.");
        let reminder = self.inlines_unescaped(&reminder);
        let wrapped = reminder.render(Some(columns)).replace('\n', " \n");
        variables.define(
            "toc-reminder",
            line(Justify::Right, crate::layout::text(&wrapped)),
        );
        variables.define(
            "modeline",
            format!("vim:tw={columns}:sw=4:ts=4:ft=help:norl:et:"),
        );
        if options.table_of_contents
            && let Block::BulletList(items) = template::table_of_contents(document, options)
        {
            let mut lines = Vec::new();
            self.contents(&items, 0, options.number_sections, &mut lines);
            variables.define("toc", lines.join("\n"));
        }
    }

    fn inlines_unescaped(&self, words: &[Inline]) -> crate::layout::Doc {
        let mut doc = crate::layout::Doc::default();
        for word in words {
            match word {
                Inline::Str(text) => doc.push(text.as_str()),
                _ => doc.push(crate::layout::space()),
            }
        }
        doc
    }

    /// One line per heading: its title, dots and a link to its tag.
    fn contents(
        &mut self,
        items: &[Vec<Block>],
        indent: usize,
        numbered: bool,
        lines: &mut Vec<String>,
    ) {
        for item in items {
            let mut inner = indent + 2;
            for block in item {
                match block {
                    Block::Plain(inlines) => {
                        let (title, target) = match inlines.as_slice() {
                            [Inline::Link(_, title, target)] => (title.as_slice(), &*target.url),
                            title => (title, ""),
                        };
                        let mut label = " ".repeat(indent);
                        let title = match title {
                            [Inline::Span(_, number), Inline::Space, title @ ..] if numbered => {
                                let number = stringify(number);
                                let dot = if number.contains('.') { "" } else { "." };
                                label.push_str(&format!("{number}{dot} "));
                                // Titles below one with a number start after it.
                                inner = indent + number.len() + 1;
                                title
                            }
                            title => title,
                        };
                        let mut bare = BareTitle {
                            text: String::new(),
                            spaced: false,
                            keeps_line_ends: self.wrap == WrapMode::Preserve,
                        };
                        bare.inlines(title);
                        label.push_str(&bare.text);
                        let tag = match target.trim_start_matches('#') {
                            "" => String::new(),
                            target => format!("|{}{target}|", self.prefix),
                        };
                        lines.push(self.contents_line(&label, &tag));
                    }
                    Block::BulletList(items) => self.contents(items, inner, numbered, lines),
                    _ => {}
                }
            }
        }
    }

    fn contents_line(&self, label: &str, tag: &str) -> String {
        const FEWEST_DOTS: usize = 3;
        let free = (self.columns + HIDDEN_MARKS).saturating_sub(tag.chars().count() + 1);
        let dots = free.saturating_sub(label.chars().count() + 1);
        if dots >= FEWEST_DOTS {
            return format!("{label} {} {tag}", ".".repeat(dots));
        }
        let indent: String = label
            .chars()
            .take_while(|character| character.is_whitespace())
            .collect();
        if free < FEWEST_DOTS {
            return format!("{indent}... {tag}");
        }
        let kept = free - FEWEST_DOTS;
        let label: String = label.chars().take(kept).collect();
        let label = label.trim_end();
        let dots = free.saturating_sub(label.chars().count());
        format!("{label}{} {tag}", ".".repeat(dots))
    }

    fn blocks(&mut self, blocks: &[Block]) -> Doc {
        let mut result = Doc::empty();
        for block in blocks {
            let rendered = self.block(block);
            result = result.above(rendered);
        }
        result
    }

    fn block(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) => self.inlines(inlines),
            Block::Para(inlines) => self.inlines(inlines).then(Doc::blank()),
            Block::LineBlock(lines) => stack(lines.iter().map(|line| {
                if line.is_empty() {
                    Doc::empty()
                } else {
                    self.inlines(line)
                }
            })),
            Block::Header(level, attr, title) => self.heading(*level, attr, title),
            Block::CodeBlock(attr, text) => {
                let language = attr.classes.first().map_or("", String::as_str);
                let mut result = Doc::from(format!(">{language}")).then(Doc::cr());
                result.push(Doc::text(text).nest(4));
                result
                    .then(Doc::cr())
                    .then(Doc::from("<").flush())
                    .then(Doc::cr())
            }
            Block::RawBlock(format, text) if format == "vimdoc" => Doc::text(text),
            Block::RawBlock(..) => Doc::empty(),
            Block::HorizontalRule => rule(self.columns),
            Block::BlockQuote(children) => self
                .blocks(children)
                .chomp_blank()
                .nest(2)
                .then(Doc::blank()),
            Block::Div(_, children) | Block::Figure(_, _, children) => self.blocks(children),
            Block::BulletList(items) => {
                let markers = vec!["- ".to_owned(); items.len()];
                self.list(&markers, items)
            }
            Block::OrderedList(attributes, items) => {
                let markers = markers(*attributes, items.len());
                self.list(&markers, items)
            }
            Block::DefinitionList(items) => self.definition_list(items),
            Block::Table(table) => self.table(table),
        }
    }

    fn heading(&mut self, level: i64, attr: &Attr, title: &[Inline]) -> Doc {
        let title = if level == 3 {
            self.inlines(&capitalized(title))
        } else {
            self.inlines(title)
        };
        // Pandoc lays the title out by itself, without wrapping: a space that
        // would start a line goes, and a last break ends the line only once.
        let title = crate::layout::Doc::from(title).render(None);
        let title = title.as_str();
        let tag = if attr.identifier.is_empty() {
            String::new()
        } else {
            format!("*{}{}*", self.prefix, attr.identifier)
        };
        let rule = match level {
            1 => Doc::from("=".repeat(self.columns)),
            2 => "-".repeat(self.columns).into(),
            _ => Doc::empty(),
        };
        let gap = (self.columns + HIDDEN_MARKS)
            .saturating_sub(title.chars().count() + tag.chars().count())
            .max(1);
        Doc::blank()
            .then(rule.above(Doc::text(title).then(format!("{}{tag}", " ".repeat(gap)))))
            // The padding is text, which a definition does not trim.
            .then(Doc::control(""))
            .then(Doc::blank())
    }

    fn list(&mut self, markers: &[String], items: &[Vec<Block>]) -> Doc {
        let separator = if items.iter().all(|item| is_tight(item)) {
            Doc::cr()
        } else {
            Doc::blank()
        };
        let items: Vec<Doc> = items
            .iter()
            .zip(markers)
            .map(|(item, marker)| {
                let content = self.blocks(item);
                // The space after a number goes when the item has nothing at
                // all. A list or quote without content still asks for a blank
                // line, which keeps it.
                let has_layout = !content.is_empty();
                let content = content.chomp_blank();
                let start = match marker.strip_suffix(' ') {
                    Some(number) if number != "-" && !has_layout => Doc::text(number),
                    Some(number) if number != "-" && !content.is_empty() => {
                        Doc::text(number).then(Doc::space())
                    }
                    _ => Doc::from(marker.as_str()),
                };
                content.hang(marker.chars().count(), start)
            })
            .collect();
        join(items, &separator).then(Doc::blank())
    }

    fn definition_term(&mut self, inlines: &[Inline]) -> Doc {
        let edge_space = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
        let leading = inlines
            .iter()
            .take_while(|inline| edge_space(inline))
            .count();
        if leading == inlines.len() {
            return Doc::text(&" ".repeat(leading));
        }
        let trailing = inlines
            .iter()
            .rev()
            .take_while(|inline| edge_space(inline))
            .count();
        let content = &inlines[leading..inlines.len() - trailing];
        let mut term = match content {
            [Inline::Span(attr, children)] if !attr.identifier.is_empty() => {
                let title = self.inlines(children).render(None);
                let tag = format!("*{}{}*", self.prefix, attr.identifier);
                let gap = (self.columns + HIDDEN_MARKS)
                    .saturating_sub(title.chars().count() + tag.chars().count())
                    .max(1);
                Doc::text(&format!("{title}{}{tag}", " ".repeat(gap)))
            }
            _ => self.inlines(content),
        };
        if leading > 0 {
            term = Doc::text(&" ".repeat(leading)).then(term);
        }
        if trailing > 0 {
            term = term.then(Doc::text(&" ".repeat(trailing)));
        }
        term
    }

    fn definition_list(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) -> Doc {
        let tight = items
            .iter()
            .all(|(_, definitions)| definitions.iter().all(|blocks| is_tight(blocks)));
        let separator = if tight { Doc::cr() } else { Doc::blank() };
        let items: Vec<Doc> = items
            .iter()
            .map(|(term, definitions)| {
                let term = self.definition_term(term);
                let mut content = Doc::empty();
                let mut previous_tight = None;
                for blocks in definitions {
                    let rendered = self.blocks(blocks);
                    let definition_tight = is_tight(blocks);
                    if content.is_empty() {
                        content = rendered;
                    } else {
                        let separator = if previous_tight == Some(true) && definition_tight {
                            Doc::cr()
                        } else {
                            Doc::blank()
                        };
                        content = content.then(separator).then(rendered);
                    }
                    previous_tight = Some(definition_tight);
                }
                term.above(content.chomp().nest(4))
            })
            .collect();
        join(items, &separator).then(Doc::blank())
    }

    fn note_section(&mut self) -> Doc {
        let notes = std::mem::take(&mut self.notes);
        if notes.is_empty() {
            return Doc::empty();
        }
        let mut result = rule(self.columns);
        for (number, note) in notes {
            let tag = format!("*footnote{number}*");
            result = result.above_blank(
                Doc::from(format!(
                    "{tag:>width$}",
                    width = self.columns + HIDDEN_MARKS
                ))
                .above(note),
            );
        }
        result
    }

    fn table(&mut self, table: &Table) -> Doc {
        let caption = self.table_caption(&table.caption.long);
        let rows: Vec<&Row> = table
            .bodies
            .iter()
            .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows))
            .chain(&table.foot.rows)
            .collect();
        let cells = || {
            let rows = table.head.rows.iter().chain(rows.iter().copied());
            rows.flat_map(|row| &row.cells)
        };
        let is_simple = !has_widths(table) && cells().all(is_one_line);
        let is_written = cells().all(|cell| cell.row_span == 1 && cell.column_span == 1)
            && (is_simple
                || cells().all(|cell| {
                    let mut blocks = cell.blocks.iter();
                    blocks.all(|block| matches!(block, Block::Plain(_)))
                }));
        if !is_written {
            // The table is not written, but its cells are laid out for their
            // notes. A cell that the spans leave no column for is dropped.
            let head = crate::roff::writer::expand_spans(&table.head.rows, table.columns.len());
            for cells in head
                .into_iter()
                .chain(crate::roff::writer::expand_after_head(table))
            {
                for blocks in cells {
                    self.blocks(blocks);
                }
            }
            return Doc::from("[TABLE]")
                .then(Doc::blank())
                .then(caption)
                .then(Doc::blank());
        }
        let mut header_rows = table.head.rows.iter();
        // A first header row without any content marks no heading.
        let head = header_rows
            .next()
            .filter(|row| row.cells.iter().any(|cell| !cell.blocks.is_empty()))
            .map_or_else(Vec::new, |row| self.row(row, table.columns.len()));
        let mut body: Vec<Vec<Doc>> = header_rows
            .map(|row| self.row(row, table.columns.len()))
            .collect();
        body.extend(rows.iter().map(|row| self.row(row, table.columns.len())));
        let content = table_rows(self.columns, table, !is_simple, &head, &body);
        Doc::blank()
            .then(content.above_blank(caption).nest(4))
            .then(Doc::blank())
    }

    fn table_caption(&mut self, blocks: &[Block]) -> Doc {
        let mut caption = Doc::empty();
        let mut line = Vec::new();
        let mut empty_boundaries = 0;
        for inline in crate::wiki::blocks_to_inlines(blocks) {
            if matches!(inline, Inline::LineBreak) {
                if line.is_empty() {
                    empty_boundaries += 1;
                } else {
                    caption = caption.then(self.inlines(&line)).then(Doc::cr());
                    line.clear();
                }
            } else {
                if empty_boundaries > 0 {
                    caption = caption.then(Doc::blanks(empty_boundaries));
                    empty_boundaries = 0;
                }
                line.push(inline);
            }
        }
        if !line.is_empty() {
            caption = caption.then(self.inlines(&line));
        }
        caption
    }

    fn row(&mut self, row: &Row, columns: usize) -> Vec<Doc> {
        row.cells
            .iter()
            // A table without columns for them drops the other cells.
            .take(columns)
            .map(|cell| self.blocks(&cell.blocks))
            .collect()
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        concat(
            inlines
                .iter()
                .map(|inline| self.inline(inline))
                .collect::<Vec<_>>(),
        )
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(text) => Doc::text(&escape(text)),
            Inline::Space => Doc::space(),
            Inline::SoftBreak => match self.wrap {
                WrapMode::Preserve => Doc::cr(),
                WrapMode::Auto => Doc::space(),
                WrapMode::None => Doc::text(" "),
            },
            // Every break is a line end of its own, so that two leave an
            // empty line.
            Inline::LineBreak => Doc::text("\n"),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Cite(_, children)
            | Inline::Span(_, children) => self.inlines(children),
            Inline::Quoted(kind, children) => {
                let mark = match kind {
                    QuoteType::SingleQuote => "'",
                    QuoteType::DoubleQuote => "\"",
                };
                self.inlines(children).inside(mark, mark)
            }
            Inline::Code(_, text) => Doc::text(&format!("`{text}`")),
            Inline::Math(_, source) => Doc::text(&format!("`${source}$`")),
            Inline::RawInline(format, text) if format == "vimdoc" => Doc::text(text),
            Inline::RawInline(..) | Inline::Image(..) => Doc::empty(),
            Inline::Link(_, children, target) => {
                let address = target
                    .url
                    .strip_prefix("mailto:")
                    .unwrap_or(target.url.as_str());
                // An autolink, also one that spells out `mailto:`, shows once.
                if crate::layout::blocks::is_uri(&target.url)
                    && matches!(children.as_slice(),
                        [Inline::Str(text)] if text == address || *text == target.url)
                {
                    return Doc::text(address);
                }
                let content = self
                    .inlines(children)
                    .trim_start_layout()
                    .chomp()
                    .nowrap()
                    .render(None);
                let content = Doc::text(content.trim_end());
                let content = content.then(Doc::space());
                if address.is_empty() {
                    content
                } else {
                    content.then(Doc::text(address))
                }
            }
            Inline::Note(content) => {
                // The number is taken before the notes inside this one, which
                // therefore share it.
                let number = self.notes.len() + 1;
                let content = self.blocks(content);
                self.notes.push((number, content));
                Doc::space().then(format!("|footnote{number}|"))
            }
        }
    }
}

fn has_widths(table: &Table) -> bool {
    let mut widths = table.columns.iter().filter_map(|column| column.width);
    widths.any(|width| width != 0.0)
}

/// Whether the cell is at most one paragraph without a line break, also not in
/// a note.
fn is_one_line(cell: &Cell) -> bool {
    if !matches!(
        cell.blocks.as_slice(),
        [] | [Block::Plain(_) | Block::Para(_)]
    ) {
        return false;
    }
    let mut has_line_break = false;
    crate::walk::blocks(&mut cell.blocks.clone(), &mut |part| {
        has_line_break |= matches!(part, crate::walk::Part::Inline(Inline::LineBreak));
    });
    !has_line_break
}

/// The rows of a table, with blank lines between them if it is `spaced`.
fn table_rows(
    line_width: usize,
    table: &Table,
    spaced: bool,
    head: &[Doc],
    body: &[Vec<Doc>],
) -> Doc {
    let has_widths = has_widths(table);
    let empty_unheaded_body_row = !has_widths
        && table.columns.len() == 1
        && head.is_empty()
        && body.len() == 1
        && body[0].iter().all(Doc::is_empty);
    let count = table.columns.len();
    let widths: Vec<usize> = table
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let widest = body
                .iter()
                .map(Vec::as_slice)
                .chain([head])
                .filter_map(|row| row.get(index))
                .map(|cell| {
                    let offset = cell.offset();
                    if has_widths {
                        cell.min_width().max(if offset > 0 { 1 } else { 0 })
                    } else {
                        offset
                    }
                })
                .max()
                .unwrap_or(0)
                + 2;
            if !has_widths {
                return widest;
            }
            // The indentation and the gaps take their share.
            let available = line_width.saturating_sub(4 + 3 * count) as f64;
            let width = column.width.unwrap_or(0.0).clamp(0.0, 1.0) * available;
            (width as usize).max(widest)
        })
        .collect();
    let lines = |cells: &[Doc], suffix: &str| -> Vec<String> {
        // A row that is short of cells still fills every column.
        let columns: Vec<Vec<String>> = widths
            .iter()
            .enumerate()
            .map(|(index, width)| {
                cells.get(index).map_or_else(
                    || vec![String::new()],
                    |cell| {
                        cell.clone()
                            .chomp_layout()
                            .render(has_widths.then_some(*width))
                            .split('\n')
                            .map(str::to_owned)
                            .collect()
                    },
                )
            })
            .collect();
        let height = columns.iter().map(Vec::len).max().unwrap_or(0);
        (0..height)
            .map(|line| {
                let mut out = String::new();
                let last = columns.len().saturating_sub(1);
                for (index, column) in columns.iter().enumerate().take(last + 1) {
                    if index > 0 {
                        out.push(' ');
                    }
                    let text = column.get(line).map_or("", String::as_str);
                    let gap = widths[index].saturating_sub(crate::layout::width(text));
                    let lead = if text.is_empty() {
                        0
                    } else {
                        match table.columns.get(index).map(|column| column.alignment) {
                            Some(Alignment::Right) => gap,
                            Some(Alignment::Center) => gap / 2,
                            _ => 0,
                        }
                    };
                    out.push_str(&" ".repeat(lead));
                    out.push_str(text);
                    if index < last {
                        out.push_str(&" ".repeat(gap - lead));
                    }
                }
                if suffix.is_empty() && empty_unheaded_body_row {
                    out.pop();
                }
                if line + 1 == height {
                    out.push_str(suffix);
                }
                out
            })
            .collect()
    };
    let head_lines = lines(head, " ~");
    let body_lines: Vec<Vec<String>> = body.iter().map(|row| lines(row, "")).collect();
    let row_doc = |lines: &[String]| Doc::text(&lines.join("\n"));
    let separator = if spaced { Doc::blank() } else { Doc::cr() };
    let mut docs = Vec::new();
    if !head.is_empty() {
        docs.push(row_doc(&head_lines));
    }
    docs.extend(body_lines.iter().map(|row| row_doc(row)));
    if docs.len() == 1 && body.is_empty() {
        docs[0].push(Doc::blank());
    }
    join(docs, &separator)
}

fn rule(columns: usize) -> Doc {
    Doc::text(&" *".repeat(columns / 2)).then(Doc::blank())
}

fn markers(attributes: ListAttributes, count: usize) -> Vec<String> {
    let style = match attributes.style {
        ListNumberStyle::Example => ListNumberStyle::Decimal,
        style => style,
    };
    let is_roman = matches!(
        style,
        ListNumberStyle::LowerRoman | ListNumberStyle::UpperRoman
    );
    let mut counter = OrderedListCounter::new(ListAttributes {
        style,
        ..attributes
    });
    let mut number = attributes.start;
    (0..count)
        .map(|_| {
            let mut marker = counter.next_marker();
            if is_roman && number <= 0 {
                // There is no Roman zero.
                marker.retain(|ch| !ch.is_ascii_digit() && ch != '-');
            }
            number = number.saturating_add(1);
            marker + " "
        })
        .collect()
}

fn is_tight(item: &[Block]) -> bool {
    match item.first() {
        None | Some(Block::Plain(_)) => true,
        Some(Block::BulletList(items) | Block::OrderedList(_, items)) => {
            items.iter().all(|item| is_tight(item))
        }
        Some(_) => false,
    }
}

/// Upper-case text, leaving code as it is.
fn capitalized(inlines: &[Inline]) -> Vec<Inline> {
    let mut inlines = inlines.to_vec();
    for inline in &mut inlines {
        match inline {
            Inline::Str(text) => *text = text.to_uppercase(),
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
            | Inline::Span(_, children) => *children = capitalized(children),
            Inline::Note(blocks) => crate::walk::blocks(blocks, &mut |part| {
                if let crate::walk::Part::Inline(Inline::Str(text)) = part {
                    *text = text.to_uppercase();
                }
            }),
            _ => {}
        }
    }
    inlines
}

/// A title as the list of contents shows it: its text without markup, with
/// the punctuation of the body.
struct BareTitle {
    text: String,
    /// Adjacent spaces run together, as they do around anything that is left out.
    spaced: bool,
    /// Line ends of the source are kept.
    keeps_line_ends: bool,
}

impl BareTitle {
    fn push(&mut self, text: &str) {
        self.text.push_str(text);
        self.spaced = false;
    }

    fn inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            match inline {
                Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                    self.push(&escape(text));
                }
                Inline::Space => {
                    if !self.spaced && !self.text.is_empty() {
                        self.text.push(' ');
                        self.spaced = true;
                    }
                }
                Inline::SoftBreak | Inline::LineBreak => {
                    if !self.text.is_empty() {
                        let line_end = self.keeps_line_ends && matches!(inline, Inline::SoftBreak);
                        self.text.push(if line_end { '\n' } else { ' ' });
                        self.spaced = false;
                    }
                }
                Inline::Quoted(kind, children) => {
                    // The closing single quote is written as an apostrophe.
                    let (open, close) = match kind {
                        QuoteType::SingleQuote => ("\u{2018}", "'"),
                        QuoteType::DoubleQuote => ("\u{201c}", "\u{201d}"),
                    };
                    self.push(open);
                    self.inlines(children);
                    self.push(close);
                }
                Inline::Emph(children)
                | Inline::Underline(children)
                | Inline::Strong(children)
                | Inline::Strikeout(children)
                | Inline::Superscript(children)
                | Inline::Subscript(children)
                | Inline::SmallCaps(children)
                | Inline::Cite(_, children)
                | Inline::Link(_, children, _)
                | Inline::Image(_, children, _)
                | Inline::Span(_, children) => self.inlines(children),
                Inline::RawInline(..) | Inline::Note(_) => {}
            }
        }
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\u{ad}' => {}
            '\u{2013}' => out.push_str("--"),
            '\u{2014}' => out.push_str("---"),
            '\u{2019}' => out.push('\''),
            '\u{2026}' => out.push_str("..."),
            _ => out.push(ch),
        }
    }
    out
}
