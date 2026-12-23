//! Plain-text writer: Markdown's block layout without its markup.
use crate::layout::grid::{GridOptions, grid_table};
use crate::layout::references::References;
use crate::layout::{
    Doc, Justify, blankline, blocks as shared, cat, cr, hang, nest, rect, space, text, vcat, vsep,
};
use crate::md::writer::reads_as_marker;
use crate::registry::{ArtifactSink, BlockPosition, FormatError, FormatOptions, Writer};
use crate::template::{self, TemplateContext};
use crate::writer::{WrapMode, sanitize_terminal_text};
use folio_core::model::{
    Alignment, Attr, Block, Document, Inline, ListAttributes, ListNumberStyle, MathType, QuoteType,
    Table, Target,
};
use folio_core::resource::ConversionContext;

pub struct PlainWriter {
    ansi: bool,
}
impl PlainWriter {
    pub fn new(ansi: bool) -> Self {
        Self { ansi }
    }
}

impl Writer for PlainWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let format = if self.ansi { "ansi" } else { "plain" };
        let output = if self.ansi {
            crate::ansi::render(document, options)?
        } else {
            render(document, options)?
        };
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new(format, format!("failed writing output: {error}")))
    }
}

/// The document body as plain text, without a template.
pub(crate) fn render(document: &Document, options: &FormatOptions) -> Result<String, FormatError> {
    let mut renderer = Renderer {
        options,
        in_list: false,
        capitals: false,
        notes: Vec::new(),
        written_notes: 0,
        links: References::default(),
        links_are_last: false,
    };
    // The notes of the metadata are written even if the rest is not.
    let metadata = template::metadata_context(document, options, &mut renderer)?;
    // The contents can take notes and link labels even if nothing prints them.
    let contents = options.table_of_contents.then(|| {
        let mut contents = [template::table_of_contents(document, options)];
        shared::clear_link_identifiers(&mut contents);
        let mut contents = cat![renderer.blocks(&contents), blankline()];
        if options.markup.reference_location == BlockPosition::Block {
            contents.push(renderer.notes_and_links());
        }
        contents
    });
    let mut variables = None;
    if template::is_wanted(options) {
        let title_block = title_block(&metadata);
        let variables = variables.insert(template::with_user_variables(metadata, options)?);
        if !document.metadata.is_empty() {
            variables.define("titleblock", title_block);
        }
        if let Some(contents) = contents {
            variables.define("toc", contents.clone());
            variables.define("table-of-contents", contents);
        }
    }
    let metadata_has_notes =
        renderer.written_notes < renderer.notes.len() || !renderer.links.is_empty();
    let mut body = renderer.blocks_and_notes(&document.blocks);
    if renderer.links_are_last && options.markup.reference_location == BlockPosition::Document {
        body = body.chomp();
    }
    // Notes of the metadata before the first heading start a paragraph.
    let starts_with_notes = options.markup.reference_location == BlockPosition::Section
        && metadata_has_notes
        && matches!(document.blocks.first(), Some(Block::Header(..)));
    if !starts_with_notes || variables.is_none() {
        body = body.nestle();
    }
    template::finish("plain", options, variables, body)
}

/// Inlines as plain text, where only line ends of the source may be kept.
pub(crate) fn inline_text(inlines: &[Inline], wrap: WrapMode) -> String {
    let options = FormatOptions {
        wrap,
        ..FormatOptions::default()
    };
    let mut renderer = Renderer {
        options: &options,
        in_list: false,
        capitals: false,
        notes: Vec::new(),
        written_notes: 0,
        links: References::default(),
        links_are_last: false,
    };
    renderer.inlines(inlines).render(None)
}

/// The title, the authors and the date on lines of their own.
fn title_block(variables: &TemplateContext) -> Doc {
    let mut authors = Doc::default();
    for (index, author) in variables.texts("author").into_iter().enumerate() {
        if index > 0 {
            authors.push("; ");
        }
        authors.push(author);
    }
    let has_authors = !authors.is_empty();
    let date = variables.text("date").unwrap_or_default();
    // Without a date the line of the authors ends with a break of its own.
    let ending = (has_authors && date.is_empty())
        .then(cr)
        .unwrap_or_default();
    cat![
        variables.text("title").unwrap_or_default(),
        cr(),
        authors,
        cr(),
        date,
        ending,
    ]
}

impl template::FragmentWriter for Renderer<'_> {
    fn keeps_last_space(&self) -> bool {
        true
    }
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        Ok(Renderer::inlines(self, inlines))
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let contents = if self.options.markup.reference_location == BlockPosition::Block {
            self.blocks_and_notes(blocks)
        } else {
            Renderer::blocks(self, blocks)
        };
        Ok(contents.nestle())
    }
}

struct Renderer<'a> {
    options: &'a FormatOptions,
    /// Plain text in a list item does not close its paragraph.
    in_list: bool,
    capitals: bool,
    notes: Vec<Vec<Block>>,
    /// How many of the notes are written.
    written_notes: usize,
    /// Targets to list after the text, which does not refer to them.
    links: References,
    /// Whether the last notes and link targets had any link targets.
    links_are_last: bool,
}

impl Renderer<'_> {
    /// The notes and link targets since the last call.
    fn notes_and_links(&mut self) -> Doc {
        let notes = self.notes();
        let columns = (self.options.wrap != WrapMode::None).then_some(self.options.columns);
        let links = self.links.definitions(columns, |_| Doc::default());
        self.links_are_last = !links.is_empty();
        cat![notes, links]
    }

    fn blocks_and_notes(&mut self, blocks: &[Block]) -> Doc {
        let mut body = Doc::default();
        for range in shared::note_ranges(blocks, self.options.markup.reference_location) {
            body.push(self.blocks(&blocks[range]));
            body.push(self.notes_and_links());
        }
        body
    }

    /// The notes since the last call.
    fn notes(&mut self) -> Doc {
        let mut notes = Doc::default();
        while self.written_notes < self.notes.len() {
            let content = std::mem::take(&mut self.notes[self.written_notes]);
            self.written_notes += 1;
            let index = self.written_notes;
            let gap = match content.first() {
                None | Some(Block::Plain(_) | Block::Para(_)) => space(),
                Some(_) => cr(),
            };
            let content = self.blocks(&content);
            notes.push(cat![
                blankline(),
                self.note_label(index),
                gap,
                content,
                blankline()
            ]);
        }
        notes
    }

    fn note_label(&self, number: usize) -> String {
        format!("[{}{number}]", self.options.identifier_prefix)
    }

    fn list_link(&mut self, content: &Doc, target: &Target, attr: &Attr) {
        if self.options.markup.reference_links {
            self.links.label(&content.render(None), target, attr);
        }
    }

    fn blocks(&mut self, blocks: &[Block]) -> Doc {
        let mut result = Doc::default();
        for (index, block) in blocks.iter().enumerate() {
            let rendered = match block {
                // Blank lines at the start of code merge with the gap before it.
                Block::CodeBlock(attributes, code) if index > 0 && code.starts_with('\n') => {
                    let code = code.trim_start_matches('\n').to_owned();
                    self.block(&Block::CodeBlock(attributes.clone(), code))
                }
                block => self.block(block),
            };
            result = vcat([result, rendered]);
        }
        result
    }

    /// Blocks of a list item or definition.
    fn item(&mut self, blocks: &[Block]) -> Doc {
        let outer = std::mem::replace(&mut self.in_list, true);
        let content = self.blocks(blocks);
        self.in_list = outer;
        content
    }

    fn block(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) if self.in_list => cat![self.inlines(inlines), cr()],
            Block::Plain(inlines) | Block::Para(inlines) => {
                let content = self.inlines(inlines);
                if content.is_empty() {
                    return content;
                }
                cat![content, blankline()]
            }
            Block::LineBlock(lines) => {
                let mut result = Doc::default();
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        result.push(text("\n"));
                    }
                    result.push(self.inlines(line));
                }
                cat![result, blankline()]
            }
            Block::Header(_, _, title) => {
                let content = self.inlines(&shared::one_line(title)).nowrap();
                if content.is_empty() {
                    return content;
                }
                cat![blankline(), content, blankline()]
            }
            Block::CodeBlock(_, code) => {
                if code.is_empty() {
                    return Doc::default();
                }
                cat![nest(4, text(&sanitize_terminal_text(code))), blankline()]
            }
            Block::RawBlock(format, source) if format == "plain" => {
                cat![text(&sanitize_terminal_text(source)), blankline()]
            }
            Block::RawBlock(..) => Doc::default(),
            Block::HorizontalRule => {
                cat![blankline(), "-".repeat(self.options.columns), blankline()]
            }
            Block::BlockQuote(children) => {
                let content = nest(2, self.blocks(children));
                if matches!(children.first(), Some(Block::DefinitionList(_))) {
                    return cat!["  ", blankline(), content, blankline()];
                }
                cat![content, blankline()]
            }
            Block::Div(_, children) => self.blocks(children),
            Block::Figure(attributes, caption, children) => {
                let [Block::Plain(inlines)] = children.as_slice() else {
                    return self.blocks(children);
                };
                let [Inline::Image(image, ..)] = inlines.as_slice() else {
                    return self.blocks(children);
                };
                // An image without attributes is written as Markdown's implicit
                // figure, whose description is the caption. Notes in the
                // description count twice.
                if *attributes != Attr::empty() || *image != Attr::empty() {
                    let content = self.blocks(children);
                    self.blocks(children);
                    return content;
                }
                let mut description = Vec::new();
                for block in &caption.long {
                    if let Block::Plain(inlines) | Block::Para(inlines) = block {
                        if !description.is_empty() {
                            description.push(Inline::LineBreak);
                        }
                        description.extend(inlines.iter().cloned());
                    }
                }
                let content = self.inlines(&description);
                if let [Inline::Image(image, _, target)] = inlines.as_slice() {
                    self.list_link(&content, target, image);
                }
                self.inlines(&description);
                cat!["[", content, "]", blankline()]
            }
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

    fn list(&mut self, markers: &[String], items: &[Vec<Block>]) -> Doc {
        let tight = items.iter().all(|item| is_tight(item));
        let mut result = Doc::default();
        for (item, marker) in items.iter().zip(markers) {
            let mut content = self.item(item).chomp().nestle();
            if matches!(item.first(), Some(Block::DefinitionList(_))) {
                content = cat!["", blankline(), content];
            }
            // Code keeps its indentation on the line of the marker.
            if matches!(item.first(), Some(Block::CodeBlock(..))) {
                content = cat!["    ", content];
            }
            result.push(hang(marker.len(), marker, content));
            result.push(if tight { cr() } else { blankline() });
        }
        cat![result, blankline()]
    }

    fn definition_list(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) -> Doc {
        let mut result = Doc::default();
        for (term, definitions) in items {
            // The first definition decides for all of them.
            let first = definitions.first().and_then(|blocks| blocks.first());
            let tight = matches!(first, None | Some(Block::Plain(_)));
            let term = self.inlines(term);
            let definitions: Vec<Doc> = definitions
                .iter()
                .map(|blocks| nest(2, self.item(blocks).chomp()))
                .collect();
            let content = if tight {
                vcat([term].into_iter().chain(definitions))
            } else {
                vsep([term].into_iter().chain(definitions))
            };
            result.push(cat![content, blankline()]);
        }
        result
    }

    fn table(&mut self, table: &Table) -> Doc {
        let caption = self.caption(table);
        let has_widths = table.columns.iter().any(|column| column.width.is_some());
        let is_simple = table.head.rows.len() <= 1
            && table.foot.rows.is_empty()
            && table
                .bodies
                .iter()
                .all(|body| body.intermediate_head.is_empty())
            && shared::all_rows(table)
                .flat_map(|row| &row.cells)
                .all(|cell| {
                    cell.row_span == 1
                        && cell.column_span == 1
                        && match cell.blocks.as_slice() {
                            [] => true,
                            [Block::Plain(_)] => true,
                            [Block::Para(_)] => !has_widths,
                            _ => false,
                        }
                });
        if !is_simple {
            let options = GridOptions {
                columns: self.options.columns,
                unwrapped: self.options.wrap == crate::writer::WrapMode::None,
                alignment_marks: true,
            };
            let content = grid_table(table, &options, &mut |blocks| self.blocks(blocks));
            return cat![content, blankline(), caption, blankline()];
        }
        let has_breaks = shared::all_rows(table)
            .flat_map(|row| &row.cells)
            .flat_map(|cell| &cell.blocks)
            .any(|block| {
                matches!(block, Block::Plain(inlines) | Block::Para(inlines)
                    if shared::contains_line_break(inlines))
            });
        // A header without content is not shown.
        let head_cells = || table.head.rows.iter().flat_map(|row| &row.cells);
        let is_headed = head_cells().any(|cell| !cell.blocks.is_empty());
        let head: Vec<Doc> = head_cells()
            .filter(|_| is_headed)
            .map(|cell| self.blocks(&cell.blocks).chomp())
            .collect();
        let rows: Vec<Vec<Doc>> = shared::body_rows(table)
            .map(|row| {
                row.cells
                    .iter()
                    .map(|cell| self.blocks(&cell.blocks).chomp())
                    .collect()
            })
            .collect();
        let content = column_table(
            table,
            &head,
            &rows,
            has_widths,
            has_widths || has_breaks,
            self.options.columns,
        );
        cat![nest(2, vsep([content, caption])), blankline()]
    }

    fn caption(&mut self, table: &Table) -> Doc {
        let mut joined = Vec::new();
        for block in &table.caption.long {
            let mut inlines = match block {
                Block::Plain(inlines) | Block::Para(inlines) => inlines.clone(),
                Block::CodeBlock(attr, code) => vec![Inline::Code(attr.clone(), code.clone())],
                _ => continue,
            };
            if !joined.is_empty() {
                joined.push(Inline::LineBreak);
            }
            joined.append(&mut inlines);
        }
        if joined.is_empty() {
            return Doc::default();
        }
        let mut caption = cat![": ", self.inlines(&joined)];
        if let Some(attributes) = attributes(&table.attr, &self.options.identifier_prefix) {
            caption.push(space());
            caption.push(attributes);
        }
        caption
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        let mut result = Doc::default();
        for (index, inline) in inlines.iter().enumerate() {
            if let [
                Inline::Space | Inline::SoftBreak,
                marker,
                Inline::Space | Inline::SoftBreak,
                ..,
            ] = &inlines[index..]
                && reads_as_marker(marker, true)
            {
                result.push(" ");
                continue;
            }
            result.push(self.inline(inline));
        }
        result
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(content) => text(&self.text(content)),
            Inline::Space => space(),
            Inline::SoftBreak => shared::soft_break(self.options),
            Inline::LineBreak => cr(),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Cite(_, children)
            | Inline::Span(_, children) => self.inlines(children),
            Inline::Link(attr, children, target) => {
                let content = self.inlines(children);
                let is_address = matches!(children.as_slice(), [Inline::Str(text)]
                    if shared::is_uri(&target.url)
                        && (*text == target.url || target.url.strip_prefix("mailto:") == Some(text)));
                if !is_address {
                    self.list_link(&content, target, attr);
                }
                content
            }
            Inline::SmallCaps(children) => {
                let outer = std::mem::replace(&mut self.capitals, true);
                let content = self.inlines(children);
                self.capitals = outer;
                content
            }
            Inline::Strikeout(children) => cat!["~~", self.inlines(children), "~~"],
            Inline::Superscript(children) => {
                script(self.inlines(children), "^", crate::plain::superscript)
            }
            Inline::Subscript(children) => {
                script(self.inlines(children), "_", crate::plain::subscript)
            }
            Inline::Quoted(kind, children) => {
                let (open, close) = quotation_marks(*kind);
                cat![
                    text(&self.text(open)),
                    self.inlines(children),
                    text(&self.text(close))
                ]
            }
            Inline::Code(_, code) => {
                let code = sanitize_terminal_text(code);
                text(&if self.capitals {
                    code.to_uppercase()
                } else {
                    code
                })
            }
            Inline::Math(kind, source) => {
                let content = match crate::texmath::tex_to_inlines(source) {
                    Ok(inlines) => self.inlines(&inlines),
                    Err(_) => {
                        let mark = if *kind == MathType::DisplayMath {
                            "$$"
                        } else {
                            "$"
                        };
                        text(&self.text(&format!("{mark}{source}{mark}")))
                    }
                };
                match kind {
                    MathType::InlineMath => content,
                    MathType::DisplayMath => cat![cr(), content, cr()],
                }
            }
            Inline::RawInline(format, source) if format == "plain" => text(&self.text(source)),
            Inline::RawInline(..) => Doc::default(),
            Inline::Image(_, alt, target) if matches!(alt.as_slice(), [Inline::Str(text)] if *text == target.url) => {
                "[]".into()
            }
            Inline::Image(attr, alt, target) => {
                let content = self.inlines(alt);
                self.list_link(&content, target, attr);
                cat!["[", content, "]"]
            }
            Inline::Note(content) => {
                self.notes.push(content.clone());
                self.note_label(self.notes.len()).into()
            }
        }
    }

    fn text(&self, content: &str) -> String {
        let mut content = sanitize_terminal_text(content);
        if self.capitals {
            content = content.to_uppercase();
        }
        if self.options.markup.ascii {
            content = crate::ascii::entity_references(&content);
        }
        content
    }
}

pub(crate) fn quotation_marks(kind: QuoteType) -> (&'static str, &'static str) {
    match kind {
        QuoteType::SingleQuote => ("\u{2018}", "\u{2019}"),
        QuoteType::DoubleQuote => ("\u{201c}", "\u{201d}"),
    }
}

/// Raised or lowered text: Unicode characters where all of it has them.
fn script(content: Doc, mark: &str, convert: fn(char) -> Option<char>) -> Doc {
    let rendered = content.render(None);
    match rendered.chars().map(convert).collect::<Option<String>>() {
        Some(converted) => text(&converted),
        None => cat![mark, "(", content, ")"],
    }
}

pub(crate) fn superscript(ch: char) -> Option<char> {
    Some(match ch {
        '1' => '\u{b9}',
        '2' => '\u{b2}',
        '3' => '\u{b3}',
        '0' | '4'..='9' => char::from_u32(0x2070 + ch.to_digit(10)?)?,
        '+' => '\u{207a}',
        '-' | '\u{2212}' => '\u{207b}',
        '=' => '\u{207c}',
        '(' => '\u{207d}',
        ')' => '\u{207e}',
        _ if ch.is_whitespace() => ch,
        _ => return None,
    })
}

pub(crate) fn subscript(ch: char) -> Option<char> {
    Some(match ch {
        '0'..='9' => char::from_u32(0x2080 + ch.to_digit(10)?)?,
        '+' => '\u{208a}',
        '-' | '\u{2212}' => '\u{208b}',
        '=' => '\u{208c}',
        '(' => '\u{208d}',
        ')' => '\u{208e}',
        _ if ch.is_whitespace() => ch,
        _ => return None,
    })
}

fn markers(attributes: ListAttributes, count: usize) -> Vec<String> {
    let is_roman = matches!(
        attributes.style,
        ListNumberStyle::LowerRoman | ListNumberStyle::UpperRoman
    );
    let mut number = attributes.start;
    shared::list_markers(attributes, count)
        .into_iter()
        .map(|mut marker| {
            if is_roman && number <= 0 {
                // There is no Roman zero.
                marker.retain(|ch| !ch.is_ascii_digit() && ch != '-');
            }
            number = number.saturating_add(1);
            // Text starts at a column that is at least four wide.
            format!(
                "{marker} {}",
                " ".repeat(3usize.saturating_sub(marker.len()))
            )
        })
        .collect()
}

/// Whether list items of this shape need no blank lines between them.
fn is_tight(item: &[Block]) -> bool {
    match item.first() {
        None | Some(Block::Plain(_)) => true,
        Some(Block::BulletList(items) | Block::OrderedList(_, items)) => {
            items.iter().all(|item| is_tight(item))
        }
        Some(_) => false,
    }
}

fn attributes(attr: &Attr, prefix: &str) -> Option<Doc> {
    let mut parts = Vec::new();
    if !attr.identifier.is_empty() {
        parts.push(format!("#{prefix}{}", attr.identifier));
    }
    parts.extend(attr.classes.iter().map(|class| format!(".{class}")));
    parts.extend(attr.key_values.iter().map(|(key, value)| {
        format!(
            "{key}=\"{}\"",
            value.replace('\\', "\\\\").replace('"', "\\\"")
        )
    }));
    if parts.is_empty() {
        return None;
    }
    let mut result = text("{");
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            result.push(space());
        }
        result.push(text(&sanitize_terminal_text(part)));
    }
    result.push("}");
    Some(result)
}

/// A table whose columns are marked by rules above or below the text.
fn column_table(
    table: &Table,
    head: &[Doc],
    rows: &[Vec<Doc>],
    has_widths: bool,
    is_multiline: bool,
    columns: usize,
) -> Doc {
    let widths: Vec<usize> = table
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let cells = || {
                rows.iter()
                    .map(Vec::as_slice)
                    .chain([head])
                    .filter_map(move |row| row.get(index))
            };
            let widest = |measure: fn(&Doc) -> usize| cells().map(measure).max().unwrap_or(0) + 2;
            if !has_widths {
                return widest(Doc::offset);
            }
            let share =
                column.width.unwrap_or(0.0).clamp(0.0, 1.0) * columns.saturating_sub(1) as f64;
            (share as usize).max(widest(Doc::min_offset))
        })
        .collect();
    let line = |cells: &[Doc]| {
        let mut result = Doc::default();
        for (index, (cell, size)) in cells.iter().zip(&widths).enumerate() {
            if index > 0 {
                result.push(rect(Justify::Left, 1, &text(" ")));
            }
            let justify = match table.columns[index].alignment {
                Alignment::Right => Justify::Right,
                Alignment::Center => Justify::Center,
                Alignment::Left | Alignment::Default => Justify::Left,
            };
            result.push(rect(justify, *size, cell));
        }
        result
    };
    let underline = text(
        &widths
            .iter()
            .map(|size| "-".repeat(*size))
            .collect::<Vec<_>>()
            .join(" "),
    );
    let total = widths.iter().sum::<usize>() + widths.len().saturating_sub(1);
    let border = if is_multiline {
        text(&"-".repeat(total))
    } else {
        Doc::default()
    };
    let lines: Vec<Doc> = rows.iter().map(|row| line(row)).collect();
    let is_headless = head.is_empty();
    let head = if is_headless {
        underline.clone()
    } else {
        vcat([border.clone(), line(head), underline.clone()])
    };
    let mut body = if is_multiline {
        vsep(lines)
    } else {
        vcat(lines)
    };
    // A lone row needs a blank line to show that rows may wrap.
    if is_multiline && rows.len() == 1 {
        body.push(blankline());
    }
    let foot = if is_headless { underline } else { border };
    vcat([head, body, foot])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::SyntaxHighlighting;

    const CODE: &str = "\x1b[22m\x1b[23m\x1b[31m\x1b[49m\x1b[24m\x1b[29m";
    use crate::registry::BufferedOutput;
    use folio_core::model::{
        Alignment, Attr, Caption, Cell, ColumnSpec, Document, Row, Table, TableBody, TableFoot,
        TableHead, Target,
    };
    use folio_core::resource::ResourceOptions;

    fn convert(name: &str, document: &Document, options: FormatOptions) -> String {
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: ".".into(),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let mut sink = BufferedOutput::default();
        PlainWriter::new(name == "ansi")
            .write(document, &options, &mut context, &mut sink)
            .unwrap();
        String::from_utf8(sink.main).unwrap()
    }
    #[test]
    fn empty_and_minimal_documents_have_stable_output() {
        assert_eq!(
            convert("plain", &Document::empty(), FormatOptions::default()),
            "\n"
        );
        let mut document = Document::empty();
        document
            .blocks
            .push(Block::Plain(vec![Inline::Str("hello".into())]));
        assert_eq!(
            convert("plain", &document, FormatOptions::default()),
            "hello\n"
        );
        document
            .blocks
            .push(Block::RawBlock("plain".into(), "fallback".into()));
        assert_eq!(
            convert("plain", &document, FormatOptions::default()),
            "hello\n\nfallback\n"
        );
    }

    #[test]
    fn plain_strips_style_and_keeps_unicode_width_for_layout() {
        let mut doc = Document::empty();
        doc.blocks.push(Block::Para(vec![
            Inline::Strong(vec![Inline::Str("bold".into())]),
            Inline::Space,
            Inline::Emph(vec![Inline::Str("東京".into())]),
        ]));
        assert_eq!(
            convert(
                "plain",
                &doc,
                FormatOptions {
                    columns: 12,
                    ..Default::default()
                }
            ),
            "bold 東京\n"
        );
    }
    #[test]
    fn links_notes_and_cjk_tables_render_under_each_wrap_mode() {
        let cell = |text: &str| Cell {
            attr: Attr::empty(),
            alignment: Alignment::Default,
            row_span: 1,
            column_span: 1,
            blocks: vec![Block::Plain(vec![Inline::Str(text.into())])],
        };
        let table = Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: vec![],
            },
            columns: vec![
                ColumnSpec {
                    alignment: Alignment::Default,
                    width: None
                };
                2
            ],
            head: TableHead {
                attr: Attr::empty(),
                rows: vec![Row {
                    attr: Attr::empty(),
                    cells: vec![cell("City"), cell("東京")],
                }],
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: vec![],
                body_rows: vec![Row {
                    attr: Attr::empty(),
                    cells: vec![cell("Osaka"), cell("京都")],
                }],
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: vec![],
            },
        };
        let mut document = Document::empty();
        document.blocks.extend([
            Block::Para(vec![
                Inline::Link(
                    Attr::empty(),
                    vec![Inline::Str("Read the report".into())],
                    Target {
                        url: "https://example.org/a/very/long/report".into(),
                        title: String::new(),
                    },
                ),
                Inline::Space,
                Inline::Note(vec![Block::Para(vec![Inline::Str("Details".into())])]),
            ]),
            Block::Table(Box::new(table)),
        ]);
        for mode in [
            crate::writer::WrapMode::Auto,
            crate::writer::WrapMode::None,
            crate::writer::WrapMode::Preserve,
        ] {
            let output = convert(
                "plain",
                &document,
                FormatOptions {
                    wrap: mode,
                    columns: 14,
                    ..Default::default()
                },
            );
            assert!(output.contains("[1]"));
            assert!(output.contains("[1] Details"));
            assert!(!output.contains("https://example.org/a/very/long/report"));
            assert!(output.contains("東京"));
            assert!(output.contains("京都"));
        }
    }

    #[test]
    fn plain_and_ansi_blockquotes_use_target_prefixes() {
        let mut document = Document::empty();
        document
            .blocks
            .push(Block::BlockQuote(vec![Block::Para(vec![
                Inline::Str("Quoted".into()),
                Inline::Space,
                Inline::Str("text.".into()),
            ])]));

        assert_eq!(
            convert("plain", &document, FormatOptions::default()),
            "  Quoted text.\n"
        );
        assert!(convert("ansi", &document, FormatOptions::default()).starts_with("│ Quoted text."));
    }

    #[test]
    fn ansi_highlights_supported_code_blocks_and_respects_disabled_mode() {
        let mut document = Document::empty();
        document.blocks.push(Block::CodeBlock(
            Attr {
                classes: vec!["rust".into()],
                ..Attr::empty()
            },
            "// note\nfn answer() { 42 }".into(),
        ));

        let default_output = convert("ansi", &document, FormatOptions::default());
        assert!(default_output.contains("\x1b[90;22;3;24m// note"));
        assert!(default_output.contains("\x1b[32;1;23;24mfn"));
        assert!(default_output.contains("\x1b[36;22;23;24m42"));

        let disabled_output = convert(
            "ansi",
            &document,
            FormatOptions {
                syntax_highlighting: SyntaxHighlighting::None,
                ..Default::default()
            },
        );
        assert!(disabled_output.contains(&format!("{CODE}fn answer() {{ 42 }}")));
        assert!(!disabled_output.contains("\x1b[32;1;23;24m"));
        assert!(!disabled_output.contains("\x1b[36;22;23;24m"));

        let plain_output = convert("plain", &document, FormatOptions::default());
        assert!(!plain_output.contains('\u{001b}'));
        assert!(plain_output.contains("fn answer() { 42 }"));
    }

    #[test]
    fn ansi_resets_style_and_keeps_content_controls_inert() {
        let mut doc = Document::empty();
        doc.blocks.extend([
            Block::Para(vec![
                Inline::Strong(vec![Inline::Str("bold".into())]),
                Inline::Space,
                Inline::Str("plain".into()),
            ]),
            Block::Para(vec![
                Inline::Quoted(QuoteType::DoubleQuote, vec![Inline::Str("quoted".into())]),
                Inline::Space,
                Inline::Str("\u{001b}[31mred".into()),
            ]),
            Block::CodeBlock(Attr::empty(), "line\u{001b}[0m".into()),
        ]);
        let output = convert("ansi", &doc, Default::default());
        assert!(
            output.contains("\x1b[1m\x1b[23m\x1b[39m\x1b[49m\x1b[24m\x1b[29mbold\x1b[0m plain")
        );
        assert!(output.contains("\x1b[22m\x1b[23m\x1b[31m\x1b[49m\x1b[24m\x1b[29mline␛[0m\x1b[0m"));
        assert!(output.contains("\x1b[0m plain"));
        assert!(output.contains("“quoted” ␛[31mred"));
        assert!(output.contains("line␛[0m\x1b[0m"));
    }
}
