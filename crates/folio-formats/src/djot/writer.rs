//! Native Djot writer.

use super::reader::identifier;
use crate::layout::blocks::{
    all_rows, breaks_lines, children_mut, edit_inline_lists, is_tight_list, list_markers, stays_in_section, soft_break, stringify, wrap_columns,
};
use crate::layout::{Doc, blankline, cat, cr, hang, prefixed, space, text, vcat, vsep, width};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Document, Inline, MathType, QuoteType, Row, Table,
    Target,
};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;

pub struct DjotWriter;

impl Writer for DjotWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut state = State {
            options,
            notes: BTreeMap::new(),
            plus_bullet: false,
            open_marks: Vec::new(),
            outermost: true,
        };
        let body = state.blocks(&document.blocks);
        state.outermost = false;
        let mut notes = Vec::new();
        for (number, blocks) in std::mem::take(&mut state.notes) {
            let marker = format!("[^{number}]:");
            let contents = state.blocks(&blocks);
            notes.push(if contents.is_empty() {
                text(&marker)
            } else {
                hang(4, format!("{marker} "), contents)
            });
        }
        let notes = vsep(notes);
        let mut output = vsep([body, notes]).render(wrap_columns(options));
        output.truncate(output.trim_end_matches('\n').len());
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("djot", format!("failed writing output: {error}")))
    }
}

struct State<'a> {
    options: &'a FormatOptions,
    notes: BTreeMap<usize, Vec<Block>>,
    /// The next bullet list follows another one and needs the other bullet.
    plus_bullet: bool,
    open_marks: Vec<&'static str>,
    /// Only divs surround the current block.
    outermost: bool,
}

fn class_attr(class: &str) -> Attr {
    Attr {
        classes: vec![class.into()],
        ..Attr::empty()
    }
}

impl State<'_> {
    /// The contents of a block other than a div.
    fn inner_blocks(&mut self, blocks: &[Block]) -> Doc {
        let outer = std::mem::replace(&mut self.outermost, false);
        let contents = self.blocks(blocks);
        self.outermost = outer;
        contents
    }

    fn blocks(&mut self, blocks: &[Block]) -> Doc {
        vsep(blocks.iter().map(|block| {
            let contents = self.block(block);
            self.plus_bullet = matches!(block, Block::BulletList(_)) && !self.plus_bullet;
            contents
        }))
    }

    fn block(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                cat![self.inlines(inlines), blankline()]
            }
            Block::LineBlock(lines) => {
                let mut contents = Doc::default();
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        contents.push(cat!["\\", cr()]);
                    }
                    contents.push(self.inlines(line));
                }
                cat![contents, blankline()]
            }
            Block::RawBlock(format, source) => {
                if format == "djot" {
                    return cat![text(source), blankline()];
                }
                let fence = "`".repeat(longest_run(source).max(2) + 1);
                cat![
                    format!("{fence}={format}"),
                    cr(),
                    text(source),
                    cr(),
                    fence,
                    blankline(),
                ]
            }
            Block::HorizontalRule => cat!["* * * *", blankline()],
            Block::Header(level, attr, inlines) => {
                let marks = "#".repeat(usize::try_from(*level).unwrap_or(0).min(512));
                let contents = self.inlines(inlines);
                let mut attr = attr.clone();
                if self.outermost && attr.identifier == identifier(&stringify(inlines)) {
                    attr.identifier.clear();
                }
                let heading = if marks.is_empty() || contents.is_empty() {
                    cat![marks, contents]
                } else {
                    cat![marks, " ", contents]
                };
                cat![block_attributes(&attr), heading, blankline()]
            }
            Block::CodeBlock(attr, code) => {
                let fence = "`".repeat(longest_run(code).max(2) + 1);
                cat![
                    block_attributes(attr),
                    fence.as_str(),
                    cr(),
                    text(code),
                    cr(),
                    fence.as_str(),
                    blankline(),
                ]
            }
            Block::BlockQuote(blocks) => {
                let contents = self.inner_blocks(blocks).chomp();
                if contents.is_empty() {
                    return cat![">", blankline()];
                }
                cat![prefixed("> ", contents), blankline()]
            }
            Block::BulletList(items) => {
                let marker = if self.plus_bullet { "+" } else { "-" };
                let markers = vec![marker.to_owned(); items.len()];
                self.list(&markers, items)
            }
            Block::OrderedList(attributes, items) => {
                self.list(&list_markers(*attributes, items.len()), items)
            }
            Block::DefinitionList(items) => {
                let mut tight = true;
                let mut contents = Vec::new();
                for (term, definitions) in items {
                    tight &= is_tight_list(&definitions[..definitions.len().min(1)]);
                    let label = self.inlines(term);
                    let mut parts = vec![label];
                    for definition in definitions {
                        parts.push(self.inner_blocks(definition));
                    }
                    let mut whole = Doc::default();
                    for (index, part) in parts.into_iter().enumerate() {
                        if index > 0 {
                            whole.push(blankline());
                        }
                        whole.push(part);
                    }
                    contents.push(item(":", whole.chomp()));
                }
                finish_list(contents, tight)
            }
            Block::Div(attr, blocks) => self.div(attr, blocks),
            Block::Figure(attr, caption, content) => self.figure(attr, caption, content),
            Block::Table(table) => self.table(table),
        }
    }

    fn list(&mut self, markers: &[String], items: &[Vec<Block>]) -> Doc {
        let mut contents = Vec::new();
        for (blocks, marker) in items.iter().zip(markers) {
            let body = self.inner_blocks(blocks).chomp();
            contents.push(item(marker, body));
        }
        finish_list(contents, is_tight_list(items))
    }

    fn div(&mut self, attr: &Attr, blocks: &[Block]) -> Doc {
        if let [Block::Header(level, header, title), rest @ ..] = blocks
            && stays_in_section(*level, rest)
            && (self.outermost || attr.classes.iter().any(|class| class == "section"))
            && !attr.classes.iter().any(|class| class == "cell")
        {
            let mut section = header.clone();
            if !attr.identifier.is_empty() {
                section.identifier.clone_from(&attr.identifier);
            }
            let classes = attr.classes.iter().filter(|class| *class != "section");
            section.classes.extend(classes.cloned());
            let mut key_values = attr.key_values.clone();
            for pair in &header.key_values {
                if !key_values.iter().any(|(key, _)| *key == pair.0) {
                    key_values.push(pair.clone());
                }
            }
            section.key_values = key_values;
            // Pandoc prints the title once more to look at it, which uses up
            // the numbers of its notes.
            self.inlines(title);
            let mut blocks = vec![Block::Header(*level, section, title.clone())];
            blocks.extend(rest.iter().cloned());
            return self.blocks(&blocks);
        }
        let is_wrapper = |(key, value): &(String, String)| key == "wrapper" && value == "1";
        if attr.key_values.iter().any(is_wrapper) {
            // The div only carries attributes for the block inside it.
            let mut attr = attr.clone();
            attr.key_values.retain(|pair| !is_wrapper(pair));
            return cat![block_attributes(&attr), self.blocks(blocks)];
        }
        let contents = self.blocks(blocks);
        fenced(attr, contents, ":".repeat(3 + fence_count(blocks)))
    }

    fn figure(&mut self, attr: &Attr, caption: &Caption, content: &[Block]) -> Doc {
        let count = 1 + fence_count(content) + fence_count(&caption.long);
        let contents = self.inner_blocks(content);
        let label = self.blocks(&caption.long);
        let caption = fenced(
            &class_attr("caption"),
            label,
            ":".repeat(3 + fence_count(&caption.long)),
        );
        fenced(attr, vsep([contents, caption]), ":".repeat(3 + count))
    }

    fn table(&mut self, table: &Table) -> Doc {
        let simple = all_rows(table)
            .flat_map(|row| &row.cells)
            .all(is_simple_cell);
        if simple {
            self.pipe_table(table)
        } else {
            self.list_table(table)
        }
    }

    fn pipe_table(&mut self, table: &Table) -> Doc {
        let mut head = self.pipe_rows(table, &table.head.rows);
        let mut body = Vec::new();
        for part in &table.bodies {
            body.extend(self.pipe_rows(table, &part.intermediate_head));
            body.extend(self.pipe_rows(table, &part.body_rows));
        }
        body.extend(self.pipe_rows(table, &table.foot.rows));
        let widths: Vec<usize> = (0..table.columns.len())
            .map(|column| {
                head.iter()
                    .chain(&body)
                    .map(|row| width(&row[column]))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let line = |row: &Vec<String>| {
            let mut line = String::from("|");
            for ((cell, size), column) in row.iter().zip(&widths).zip(&table.columns) {
                let missing = size - width(cell);
                let left = match column.alignment {
                    Alignment::Right => missing,
                    Alignment::Center => missing / 2,
                    _ => 0,
                };
                line.push_str(&format!(
                    " {}{cell}{} |",
                    " ".repeat(left),
                    " ".repeat(missing - left)
                ));
            }
            text(&line)
        };
        let aligned = table
            .columns
            .iter()
            .any(|column| column.alignment != Alignment::Default);
        let mut lines: Vec<Doc> = head.drain(..).map(|row| line(&row)).collect();
        if !lines.is_empty() || aligned {
            let mut rule = String::from("|");
            for (column, size) in table.columns.iter().zip(&widths) {
                rule.push_str(&match column.alignment {
                    Alignment::Left => format!(":{}", "-".repeat(size + 1)),
                    Alignment::Right => format!("{}:", "-".repeat(size + 1)),
                    Alignment::Center => format!(":{}:", "-".repeat(*size)),
                    Alignment::Default => "-".repeat(*size),
                });
                rule.push('|');
            }
            lines.push(text(&rule));
        }
        lines.extend(body.iter().map(line));
        let mut whole = cat![block_attributes(&table.attr), vcat(lines), blankline()];
        if !table.caption.long.is_empty() {
            let caption = self.blocks(&table.caption.long);
            whole.push(hang(2, "^ ", caption));
            whole.push(blankline());
        }
        whole
    }

    /// The rows with an empty cell wherever a span covers the grid.
    fn pipe_rows(&mut self, table: &Table, rows: &[Row]) -> Vec<Vec<String>> {
        full_rows(table.columns.len(), rows)
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|cell| {
                        cell.map_or_else(String::new, |cell| {
                            self.blocks(&cell.blocks).chomp().render(None)
                        })
                    })
                    .collect()
            })
            .collect()
    }

    /// Cells with several blocks do not fit a pipe table, so the table
    /// becomes a list of rows.
    fn list_table(&mut self, table: &Table) -> Doc {
        let count = table.columns.len();
        let mut rows = Vec::new();
        let mut sections: Vec<&[Row]> = vec![&table.head.rows];
        for part in &table.bodies {
            sections.push(&part.intermediate_head);
            sections.push(&part.body_rows);
        }
        sections.push(&table.foot.rows);
        if table.head.rows.is_empty() {
            rows.push(vec![Block::BulletList(Vec::new())]);
        }
        for section in sections {
            for row in full_rows(count, section) {
                let cells = row
                    .into_iter()
                    .map(|cell| cell.map_or_else(Vec::new, |cell| cell.blocks.clone()))
                    .collect();
                rows.push(vec![Block::BulletList(cells)]);
            }
        }
        let marker = if self.plus_bullet { "+" } else { "-" };
        let mut contents = Vec::new();
        for row in &rows {
            let [Block::BulletList(cells)] = row.as_slice() else {
                continue;
            };
            let bullet = if self.plus_bullet { "+" } else { "-" };
            let mut inner = Vec::new();
            for cell in cells {
                inner.push(item(bullet, self.inner_blocks(cell).chomp()));
            }
            self.plus_bullet = !self.plus_bullet;
            let body = vsep(inner);
            contents.push(if body.is_empty() {
                text(&format!("{marker} "))
            } else {
                item(marker, body)
            });
        }
        cat![
            block_attributes(&class_attr("table")),
            vsep(contents),
            blankline()
        ]
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        let mut whole = Doc::default();
        if matches!(inlines.first(), Some(Inline::Space | Inline::SoftBreak)) {
            whole.push("{}");
        }
        whole.push(self.sequence(inlines));
        whole
    }

    fn sequence(&mut self, inlines: &[Inline]) -> Doc {
        let mut whole = Doc::default();
        for (index, inline) in inlines.iter().enumerate() {
            let before = index.checked_sub(1).map(|index| &inlines[index]);
            let after = inlines.get(index + 1);
            match inline {
                Inline::Str(source) => {
                    let mut around = Surroundings {
                        colon_opens: before.is_none_or(|before| {
                            !matches!(before, Inline::Space | Inline::Str(_))
                        }),
                        following: String::new(),
                        before_space: matches!(after, Some(Inline::Space)),
                    };
                    for next in &inlines[index + 1..] {
                        let Inline::Str(next) = next else { break };
                        around.following.push_str(next);
                    }
                    whole.push(breakable(&escape(source, around, true)));
                }
                Inline::Space | Inline::SoftBreak => {
                    let hard = *inline == Inline::Space;
                    if hard && matches!(before, Some(Inline::LineBreak)) {
                        whole.push("{}");
                    }
                    if matches!(after, Some(Inline::Space)) {
                        whole.push(" ");
                    } else if !(hard && matches!(after, Some(Inline::LineBreak))) {
                        whole.push(self.inline(inline));
                    }
                }
                _ => whole.push(self.inline(inline)),
            }
        }
        whole
    }

    /// Braces are needed where the bare mark would not open or close, and
    /// for a mark inside the same mark.
    fn styled(&mut self, mark: &'static str, inner: &[Inline]) -> Doc {
        let nested = self.open_marks.contains(&mark);
        self.open_marks.push(mark);
        let contents = self.sequence(inner);
        self.open_marks.pop();
        let blank = |inline: Option<&Inline>| {
            inline.is_none_or(|inline| {
                matches!(
                    inline,
                    Inline::Space | Inline::SoftBreak | Inline::LineBreak
                )
            })
        };
        if nested || blank(inner.first()) || blank(inner.last()) {
            cat![format!("{{{mark}"), contents, format!("{mark}}}")]
        } else {
            cat![mark, contents, mark]
        }
    }

    fn enclosed(&mut self, open: &str, inner: &[Inline], close: &str) -> Doc {
        cat![open, self.sequence(inner), close]
    }

    fn span(&mut self, attr: &Attr, inner: &[Inline]) -> Doc {
        let contents = self.enclosed("[", inner, "]");
        if *attr == Attr::empty() {
            cat![contents, "{}"]
        } else {
            cat![contents, attributes(attr, None)]
        }
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(_) => Doc::default(),
            Inline::Space => space(),
            Inline::SoftBreak => soft_break(self.options),
            Inline::LineBreak => cat!["\\", cr()],
            Inline::Emph(inner) => self.styled("_", inner),
            Inline::Strong(inner) => self.styled("*", inner),
            Inline::Superscript(inner) => self.styled("^", inner),
            Inline::Subscript(inner) => self.styled("~", inner),
            Inline::Strikeout(inner) => self.enclosed("{-", inner, "-}"),
            Inline::Underline(inner) => self.span(&class_attr("underline"), inner),
            Inline::SmallCaps(inner) => self.span(&class_attr("smallcaps"), inner),
            Inline::Quoted(QuoteType::SingleQuote, inner) => self.styled("'", inner),
            Inline::Quoted(QuoteType::DoubleQuote, inner) => self.styled("\"", inner),
            Inline::Cite(_, inner) => self.sequence(inner),
            Inline::Code(attr, code) => {
                cat![verbatim(code), attributes(attr, None)]
            }
            Inline::Math(MathType::InlineMath, source) => {
                text(&format!("${}", verbatim(source)))
            }
            Inline::Math(MathType::DisplayMath, source) => {
                text(&format!("$${}", verbatim(source)))
            }
            Inline::RawInline(format, source) => {
                if format == "djot" {
                    text(source)
                } else {
                    text(&format!("{}{{={format}}}", verbatim(source)))
                }
            }
            Inline::Link(attr, inner, target) => {
                if let [Inline::Str(label)] = inner.as_slice() {
                    let address = target.url.strip_prefix("mailto:").unwrap_or(&target.url);
                    if label == address {
                        let mut attr = attr.clone();
                        attr.classes.retain(|class| class != "uri" && class != "email");
                        let title = (!target.title.is_empty()).then_some(target.title.as_str());
                        return cat![format!("<{address}>"), attributes(&attr, title)];
                    }
                }
                cat![self.enclosed("[", inner, "]"), destination(attr, target)]
            }
            Inline::Image(attr, alt, target) => {
                cat![self.enclosed("![", alt, "]"), destination(attr, target)]
            }
            Inline::Note(blocks) => {
                let number = number_note(&mut self.notes, blocks.clone());
                text(&format!("[^{number}]"))
            }
            Inline::Span(attr, inner) => {
                if attr.identifier.is_empty()
                    && attr.classes == ["mark"]
                    && attr.key_values.is_empty()
                {
                    self.enclosed("{=", inner, "=}")
                } else {
                    self.span(attr, inner)
                }
            }
        }
    }
}

/// Number a note and the notes inside it. A note inside another one takes
/// the same number and is lost.
fn number_note(notes: &mut BTreeMap<usize, Vec<Block>>, mut blocks: Vec<Block>) -> usize {
    fn number_inside(notes: &mut BTreeMap<usize, Vec<Block>>, inlines: &mut [Inline]) {
        for inline in inlines {
            if let Inline::Note(blocks) = inline {
                let number = number_note(notes, std::mem::take(blocks));
                *inline = Inline::RawInline("djot".into(), format!("[^{number}]"));
            } else if let Some(inner) = children_mut(inline) {
                number_inside(notes, inner);
            }
        }
    }
    let number = notes.len() + 1;
    edit_inline_lists(&mut blocks, &mut |inlines| number_inside(notes, inlines));
    notes.insert(number, blocks);
    number
}

fn is_simple_cell(cell: &Cell) -> bool {
    match cell.blocks.as_slice() {
        [] => true,
        [Block::Plain(inlines) | Block::Para(inlines)] => {
            !breaks_lines(inlines)
        }
        _ => false,
    }
}

/// The rows as a full grid, with `None` where a span covers a slot.
fn full_rows(count: usize, rows: &[Row]) -> Vec<Vec<Option<&Cell>>> {
    let mut covered = vec![0_i64; count];
    let mut result = Vec::new();
    for row in rows {
        let mut line = vec![None; count];
        let mut column = 0;
        for cell in &row.cells {
            while column < count && covered[column] > 0 {
                column += 1;
            }
            if column >= count {
                break;
            }
            line[column] = Some(cell);
            let span = usize::try_from(cell.column_span).unwrap_or(1).max(1);
            let end = column.saturating_add(span).min(count);
            covered[column..end].fill(cell.row_span.max(1));
            column = end;
        }
        for remaining in &mut covered {
            *remaining = (*remaining - 1).max(0);
        }
        result.push(line);
    }
    result
}

fn item(marker: &str, contents: Doc) -> Doc {
    if contents.is_empty() {
        text(marker)
    } else {
        hang(marker.len() + 1, format!("{marker} "), contents)
    }
}

fn finish_list(items: Vec<Doc>, tight: bool) -> Doc {
    let contents = if tight { vcat(items) } else { vsep(items) };
    cat![contents, blankline()]
}

fn fenced(attr: &Attr, contents: Doc, fence: String) -> Doc {
    cat![
        block_attributes(attr),
        fence.as_str(),
        cr(),
        contents,
        cr(),
        fence.as_str(),
        blankline(),
    ]
}

/// How many fences the blocks open at the start of a line. The fence around
/// them must be longer than any fence inside it.
fn fence_count(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|block| match block {
            Block::Div(_, inner) => 1 + fence_count(inner),
            Block::Figure(_, caption, content) => {
                2 + fence_count(content) + fence_count(&caption.long)
            }
            _ => 0,
        })
        .sum()
}

fn longest_run(source: &str) -> usize {
    source
        .split(|ch| ch != '`')
        .map(str::len)
        .max()
        .unwrap_or(0)
}

fn verbatim(source: &str) -> String {
    let fence = "`".repeat(longest_run(source) + 1);
    let before = if source.starts_with('`') { " " } else { "" };
    let after = if source.ends_with('`') { " " } else { "" };
    format!("{fence}{before}{source}{after}{fence}")
}

fn destination(attr: &Attr, target: &Target) -> Doc {
    let title = (!target.title.is_empty()).then_some(target.title.as_str());
    cat![format!("({})", target.url), attributes(attr, title)]
}

fn block_attributes(attr: &Attr) -> Doc {
    let attributes = attributes(attr, None);
    if attributes.is_empty() {
        attributes
    } else {
        cat![attributes, cr()]
    }
}

fn attributes(attr: &Attr, title: Option<&str>) -> Doc {
    let quote = |value: &str| escape(value, Surroundings::default(), false);
    let mut parts = Vec::new();
    if let Some(title) = title {
        parts.push(format!("title=\"{}\"", quote(title)));
    }
    if !attr.identifier.is_empty() {
        parts.push(format!("#{}", attr.identifier));
    }
    parts.extend(attr.classes.iter().map(|class| format!(".{class}")));
    parts.extend(
        attr.key_values
            .iter()
            .map(|(key, value)| format!("{key}=\"{}\"", quote(value))),
    );
    if parts.is_empty() {
        return Doc::default();
    }
    let mut whole = text("{");
    for (index, part) in parts.into_iter().enumerate() {
        if index > 0 {
            whole.push(space());
        }
        whole.push(part);
    }
    whole.push("}");
    whole
}

/// Text whose single spaces may become line breaks.
fn breakable(source: &str) -> Doc {
    let mut whole = Doc::default();
    let mut words = source.split(' ').peekable();
    while let Some(word) = words.next() {
        whole.push(word);
        match words.peek() {
            Some(next) if next.is_empty() => whole.push(" "),
            Some(_) => whole.push(space()),
            None => {}
        }
    }
    whole
}

/// What a piece of text is printed next to.
#[derive(Default)]
struct Surroundings {
    /// Nothing precedes it that would keep a colon from opening a symbol.
    colon_opens: bool,
    /// Text that directly continues this piece.
    following: String,
    before_space: bool,
}

fn escape(source: &str, around: Surroundings, spell: bool) -> String {
    let chars: Vec<char> = source.chars().chain(around.following.chars()).collect();
    let count = source.chars().count();
    let mut out = String::with_capacity(source.len());
    for (index, &ch) in chars[..count].iter().enumerate() {
        let next = chars.get(index + 1).copied();
        let special = match ch {
            '\\' | '*' | '_' | '`' | '|' | '<' | '>' | '~' | '^' | '[' | ']' | '{' | '}' | '\''
            | '"' | '!' => true,
            '$' => match next {
                Some(next) => next == '`',
                None => !around.before_space,
            },
            ':' => {
                (index == 0 && around.colon_opens) || next.is_some_and(|next| !next.is_whitespace())
            }
            '-' => next == Some('-'),
            '.' => next == Some('.') && chars.get(index + 2) == Some(&'.'),
            _ => false,
        };
        if special {
            out.push('\\');
        }
        match ch {
            '\u{2019}' if spell => out.push('\''),
            '\u{201c}' if spell => out.push('"'),
            '\u{2026}' if spell => out.push_str("..."),
            '\u{2014}' if spell => out.push_str("---"),
            '\u{2013}' if spell => out.push_str("--"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typographic_punctuation_is_spelled_in_ascii() {
        assert_eq!(escape("it’s — so…", Surroundings::default(), true), "it's --- so...");
        assert_eq!(escape("--", Surroundings::default(), true), "\\--");
    }

    #[test]
    fn verbatim_text_outlasts_its_backticks() {
        assert_eq!(verbatim("a`b"), "``a`b``");
        assert_eq!(verbatim("``"), "``` `` ```");
    }
}
