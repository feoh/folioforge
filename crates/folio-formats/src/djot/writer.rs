//! Native Djot writer.

use super::reader::identifier;
use crate::layout::blocks::{
    breaks_lines, full_rows, is_tight_list, list_markers, row_sections, soft_break,
    stays_container, stays_in_section, stringify,
};
use crate::layout::{
    Doc, Node, after_break, blankline, cat, cr, hang_after_space, nest, prefixed, space, text,
    vcat, vsep, width,
};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template;
use crate::xml_doc::ends_section;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Document, Inline, ListNumberStyle, MathType, QuoteType,
    Row, Table, Target,
};
use folio_core::resource::ConversionContext;
use std::collections::{BTreeMap, BTreeSet};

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
            notes: Vec::new(),
            title_notes: BTreeMap::new(),
            references: BTreeMap::new(),
            headings: BTreeMap::new(),
            generated_ids: BTreeSet::new(),
            plus_bullet: false,
            open_marks: Vec::new(),
            outermost: true,
        };
        let variables = template::begin(document, options, &mut state)?;
        state.notes.clear();
        state.title_notes.clear();
        state.references.clear();
        state.headings.clear();
        collect_generated_ids(&document.blocks, &mut state.generated_ids);
        state.outermost = true;
        let body = state.blocks(&document.blocks);
        let mut body = vsep([body, state.definitions()]);
        if document.blocks.is_empty() {
            // The template takes one of them away.
            body = cat![cr(), cr()];
        }
        let output = template::finish("djot", options, variables, body)?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("djot", format!("failed writing output: {error}")))
    }
}

struct State<'a> {
    options: &'a FormatOptions,
    /// Contents of the numbered notes.
    notes: Vec<(String, Doc)>,
    /// Notes numbered while looking at a title. They are written first, in
    /// the order of their numbers as text, so that `10` comes before `2`.
    title_notes: BTreeMap<String, Doc>,
    /// Definitions of numbered links and images, also ordered as text.
    references: BTreeMap<String, Doc>,
    /// Addresses of the headings so far, whose titles are labels for them.
    headings: BTreeMap<String, String>,
    /// The identifiers that sections of the document get from their titles.
    generated_ids: BTreeSet<String>,
    /// The next bullet list follows another one and needs the other bullet.
    plus_bullet: bool,
    open_marks: Vec<&'static str>,
    /// Only divs surround the current block.
    outermost: bool,
}
impl template::FragmentWriter for State<'_> {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let content = State::inlines(self, inlines, false);
        Ok(vsep([content, self.definitions().chomp()]))
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        self.plus_bullet = false;
        let content = State::blocks(self, blocks);
        let notes = self.definitions();
        self.plus_bullet = false;
        Ok(vsep([content, notes]))
    }
}

/// Collect the identifiers of sections that equal what their title gives. A div
/// around a single section names it.
fn collect_generated_ids(blocks: &[Block], ids: &mut BTreeSet<String>) {
    let add = |name: &str, title: &[Inline], ids: &mut BTreeSet<String>| {
        if name == identifier(&stringify(title)) {
            ids.insert(name.to_owned());
        }
    };
    for block in blocks {
        match block {
            Block::Header(_, attr, title) => add(&attr.identifier, title, ids),
            Block::Div(attr, inner) => match inner.as_slice() {
                [Block::Header(_, _, title), rest @ ..]
                    if is_section(inner) && !attr.identifier.is_empty() =>
                {
                    add(&attr.identifier, title, ids);
                    collect_generated_ids(rest, ids);
                }
                inner => collect_generated_ids(inner, ids),
            },
            _ => {}
        }
    }
}

fn class_attr(class: &str) -> Attr {
    Attr {
        classes: vec![class.into()],
        ..Attr::empty()
    }
}

fn is_wrapper(attr: &Attr) -> bool {
    attr.key_values
        .iter()
        .any(|(key, value)| key == "wrapper" && value == "1")
}

fn without_wrapper_marker(attr: &Attr) -> Option<Attr> {
    if !is_wrapper(attr) {
        return None;
    }
    let mut attr = attr.clone();
    attr.key_values
        .retain(|(key, value)| key != "wrapper" || value != "1");
    Some(attr)
}

impl State<'_> {
    /// The links and notes collected so far, which are then forgotten.
    fn definitions(&mut self) -> Doc {
        let references = std::mem::take(&mut self.references);
        let notes = std::mem::take(&mut self.title_notes)
            .into_iter()
            .chain(std::mem::take(&mut self.notes));
        let notes = vsep(notes.map(|(number, contents)| {
            let marker = format!("[^{number}]:");
            if contents.is_empty() {
                text(&marker)
            } else {
                cat![marker, space(), nest(4, contents)]
            }
        }));
        cat![vcat(references.into_values()), cr(), notes]
    }

    /// Number a note after printing its contents. A note inside another one
    /// takes the same number and is lost.
    fn note(&mut self, blocks: &[Block]) -> Doc {
        let earlier = self.notes.len();
        let number = (self.title_notes.len() + earlier + 1).to_string();
        let plus_bullet = std::mem::replace(&mut self.plus_bullet, false);
        let open_marks = std::mem::take(&mut self.open_marks);
        let contents = self.inner_blocks(blocks);
        self.plus_bullet = plus_bullet;
        self.open_marks = open_marks;
        let shown = text(&format!("[^{number}]"));
        self.notes.truncate(earlier);
        self.notes.push((number, contents));
        shown
    }

    /// The address and attributes after the label of a link or an image.
    fn destination(&mut self, attr: &Attr, target: &Target) -> Doc {
        let title = (!target.title.is_empty()).then_some(target.title.as_str());
        if !self.options.markup.reference_links {
            return cat![format!("({})", target.url), attributes(attr, title)];
        }
        let label = (self.references.len() + 1).to_string();
        let mut definition = attributes(attr, title);
        if !definition.is_empty() {
            definition.push(cr());
        }
        definition.push(format!("[{label}]: {}", target.url));
        let shown = cat![format!("[{label}]"), attributes(attr, title)];
        self.references.insert(label, definition);
        shown
    }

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
            self.plus_bullet = match block {
                Block::BulletList(_) => !self.plus_bullet,
                Block::Table(table) if !simple_table(table) => !self.plus_bullet,
                // The blocks in a wrapper count as blocks out here.
                Block::Div(attr, inner) if is_wrapper(attr) && !inner.is_empty() => {
                    self.plus_bullet
                }
                _ => false,
            };
            contents
        }))
    }

    fn block(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                cat![self.inlines(inlines, self.outermost), blankline()]
            }
            Block::LineBlock(lines) => {
                let mut lines = lines.clone();
                for line in &mut lines {
                    while line.last() == Some(&Inline::Space) {
                        line.pop();
                    }
                }
                let lines = lines.join(&Inline::LineBreak);
                cat![self.inlines(&lines, false), blankline()]
            }
            Block::RawBlock(format, source) => {
                if format == "djot" {
                    return cat![text(source), blankline()];
                }
                let fence = fence_for(source);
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
                if self.outermost {
                    self.look_at_title(inlines);
                }
                let contents = self.inlines(inlines, false);
                if self.outermost && !attr.identifier.is_empty() {
                    self.headings
                        .entry(stringify(inlines))
                        .or_insert_with(|| format!("#{}", attr.identifier));
                }
                let mut attr = attr.clone();
                let is_generated = if self.outermost {
                    attr.identifier == identifier(&stringify(inlines))
                } else {
                    self.generated_ids.contains(&attr.identifier)
                };
                if is_generated {
                    attr.identifier.clear();
                }
                // Its section takes the last role of each kind, which come first, and
                // has the class of that name already.
                if self.outermost {
                    attr.classes.retain(|class| class != "section");
                    attr.key_values = roles_first(&attr.key_values);
                }
                let heading = if marks.is_empty() || contents.is_empty() {
                    cat![marks, contents]
                } else {
                    cat![marks, space(), contents]
                };
                cat![block_attributes(&attr), heading, blankline()]
            }
            Block::CodeBlock(attr, code) => {
                let fence = fence_for(code);
                let language = attr
                    .key_values
                    .iter()
                    .find(|(key, _)| key == "lang")
                    .map(|(_, language)| language)
                    .filter(|language| !language.is_empty());
                cat![
                    block_attributes(attr),
                    fence.as_str(),
                    language.map_or(Doc::default(), |language| { cat![space(), text(language)] }),
                    cr(),
                    text(code),
                    cr(),
                    fence.as_str(),
                    blankline(),
                ]
            }
            Block::BlockQuote(blocks) => {
                if blocks.is_empty() {
                    return cat![">", blankline()];
                }
                let mut contents = self.inner_blocks(blocks).chomp_after_line_feeds();
                if contents.is_empty() {
                    contents.push(blankline());
                }
                cat![prefixed("> ", contents), blankline()]
            }
            Block::BulletList(items) => {
                let marker = if self.plus_bullet { "+" } else { "-" };
                let markers = vec![marker.to_owned(); items.len()];
                self.list(&markers, items)
            }
            Block::OrderedList(attributes, items) => {
                // Letters go round, also before the first one.
                let mut attributes = *attributes;
                if attributes.start < 1
                    && matches!(
                        attributes.style,
                        ListNumberStyle::LowerAlpha | ListNumberStyle::UpperAlpha
                    )
                {
                    attributes.start = (attributes.start - 1).rem_euclid(26) + 1;
                }
                self.list(&list_markers(attributes, items.len()), items)
            }
            Block::DefinitionList(items) => {
                let mut tight = true;
                let mut contents = Vec::new();
                for (term, definitions) in items {
                    let empty_leading_definition = !term.is_empty()
                        && definitions.first().is_some_and(Vec::is_empty)
                        && !is_tight_list(definitions);
                    tight &= !empty_leading_definition
                        && definitions.first().is_none_or(|definition| {
                            is_tight_list(std::slice::from_ref(definition))
                        });
                    let mut parts = Vec::new();
                    if !term.is_empty() {
                        parts.push(self.inlines(term, false));
                    }
                    for definition in definitions {
                        parts.push(self.inner_blocks(definition));
                    }
                    parts.retain(|part| !part.is_empty());
                    let mut whole = Doc::default();
                    for (index, part) in parts.into_iter().enumerate() {
                        if index > 0 {
                            whole.push(blankline());
                        }
                        whole.push(part);
                    }
                    contents.push(item(":", whole.chomp_after_line_feeds()));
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
        let tight = is_tight_list(items);
        for (blocks, marker) in items.iter().zip(markers) {
            let body = self.inner_blocks(blocks);
            let body = if tight {
                body.chomp()
            } else {
                body.chomp_after_line_feeds()
            };
            // An item whose text is empty keeps the space after its marker in a
            // loose list, and so does one that is only a space.
            let is_blank = |inlines: &[Inline]| {
                (!tight || !inlines.is_empty())
                    && inlines.iter().all(|inline| matches!(inline, Inline::Space))
            };
            let is_empty = |inline: &Inline| matches!(inline, Inline::Str(text) if text.is_empty());
            if matches!(blocks.as_slice(), [Block::Para(inlines)] if inlines.iter().all(is_empty))
                || matches!(blocks.as_slice(), [Block::Plain(inlines)] if is_blank(inlines))
            {
                contents.push(text(&format!("{marker} ")));
            } else {
                contents.push(item(marker, body));
            }
        }
        finish_list(contents, tight)
    }

    /// Pandoc prints the title of a section once more to look at it, which
    /// uses up the numbers of its notes and links.
    fn look_at_title(&mut self, title: &[Inline]) {
        let earlier = self.notes.len();
        self.inlines(title, false);
        self.title_notes.extend(self.notes.drain(earlier..));
    }

    fn div(&mut self, attr: &Attr, blocks: &[Block]) -> Doc {
        if let Some(attr) = without_wrapper_marker(attr) {
            return self.wrapper(blocks, &[attr]);
        }
        if let [Block::Header(level, header, title), rest @ ..] = blocks {
            if self.outermost && stays_in_section(*level, rest) && !stays_container(attr) {
                let mut section = heading_attributes(
                    header,
                    &attr.identifier,
                    attr.classes.iter().filter(|class| *class != "section"),
                    &attr.key_values,
                );
                // The class of the section itself comes last.
                if let Some(index) = section.classes.iter().position(|class| class == "section") {
                    let class = section.classes.remove(index);
                    section.classes.push(class);
                }
                // The heading takes them as they are, in this order.
                let mut bare = section.clone();
                bare.key_values.clear();
                let generated = bare.identifier == identifier(&stringify(title));
                let mut shown = section;
                if generated {
                    shown.identifier.clear();
                } else {
                    self.headings
                        .entry(stringify(title))
                        .or_insert_with(|| format!("#{}", bare.identifier));
                    bare.identifier.clear();
                }
                bare.classes.clear();
                let mut blocks = vec![Block::Header(*level, bare, title.clone())];
                blocks.extend(rest.iter().cloned());
                return cat![block_attributes(&shown), self.blocks(&blocks)];
            }
            if !self.outermost
                && let Some((first, classes)) = attr.classes.split_first()
                && first == "section"
            {
                self.look_at_title(title);
                let mut section = Attr {
                    classes: classes.to_vec(),
                    key_values: last_of_each(&attr.key_values),
                    ..attr.clone()
                };
                // The identifier a section would get anyway is not printed.
                if section.identifier == identifier(&stringify(title))
                    || self.generated_ids.contains(&section.identifier)
                {
                    section.identifier.clear();
                }
                // The identifier of the section replaces that of its heading.
                let mut own = header.clone();
                own.identifier.clear();
                own.classes.retain(|class| !classes.contains(class));
                let mut blocks = vec![Block::Header(*level, Attr::empty(), title.clone())];
                blocks.extend(rest.iter().cloned());
                return cat![merged_attributes(&section, &[own]), self.blocks(&blocks)];
            }
        }
        let contents = self.blocks(blocks);
        fenced(
            attr,
            contents,
            ":".repeat(3 + fence_count_in(attr, blocks, self.outermost)),
        )
    }

    /// The blocks of a div that only carries attributes for them. The first
    /// attributes are those of the innermost div.
    fn wrapper(&mut self, blocks: &[Block], added: &[Attr]) -> Doc {
        // Where headings open sections, a section takes the attributes on its
        // heading alone.
        let mut section = None;
        vsep(blocks.iter().map(|block| {
            let inside = match block {
                Block::Header(level, ..) if section.is_none_or(|open| *level <= open) => {
                    section = self.outermost.then_some(*level);
                    false
                }
                _ => section.is_some(),
            };
            let contents = if inside {
                self.block(block)
            } else {
                self.wrapped(block, added)
            };
            self.plus_bullet = matches!(block, Block::BulletList(_)) && !self.plus_bullet;
            contents
        }))
    }

    /// A block with the attributes of the wrappers around it added to its own.
    fn wrapped(&mut self, block: &Block, added: &[Attr]) -> Doc {
        if let Block::Div(attr, blocks) = block
            && let Some(attr) = without_wrapper_marker(attr)
        {
            let added = std::iter::once(attr).chain(added.iter().cloned());
            return self.wrapper(blocks, &added.collect::<Vec<_>>());
        }
        let mut block = block.clone();
        if let Block::Header(_, attr, title) = &mut block {
            let mut own = attr.clone();
            *attr = Attr::empty();
            // The identifier a heading would get anyway is not printed.
            let generated = identifier(&stringify(title));
            if self.outermost && own.identifier == generated {
                own.identifier.clear();
                attr.identifier = generated;
            }
            if !self.outermost {
                return cat![merged_attributes(&own, added), self.block(&block)];
            }
            let merged = added.iter().fold(own, |own, added| {
                heading_attributes(
                    &own,
                    &added.identifier,
                    added.classes.iter(),
                    &added.key_values,
                )
            });
            return cat![block_attributes(&merged), self.block(&block)];
        }
        let own = match &mut block {
            Block::CodeBlock(attr, _) | Block::Figure(attr, ..) => {
                std::mem::replace(attr, Attr::empty())
            }
            Block::Div(attr, _) => std::mem::replace(attr, Attr::empty()),
            Block::Table(table) => std::mem::replace(&mut table.attr, Attr::empty()),
            _ => Attr::empty(),
        };
        cat![merged_attributes(&own, added), self.block(&block)]
    }

    fn figure(&mut self, attr: &Attr, caption: &Caption, content: &[Block]) -> Doc {
        let count =
            1 + fence_count(content, self.outermost) + fence_count(&caption.long, self.outermost);
        let contents = self.inner_blocks(content);
        let label = self.blocks(&caption.long);
        let caption = fenced(
            &class_attr("caption"),
            label,
            ":".repeat(3 + fence_count(&caption.long, self.outermost)),
        );
        fenced(attr, vsep([contents, caption]), ":".repeat(3 + count))
    }

    fn table(&mut self, table: &Table) -> Doc {
        if simple_table(table) {
            self.pipe_table(table)
        } else {
            self.list_table(table)
        }
    }

    fn pipe_table(&mut self, table: &Table) -> Doc {
        let notes_before = self.notes.len();
        // Without columns, the head is not printed.
        let head = if table.columns.is_empty() {
            Vec::new()
        } else {
            self.pipe_rows(table, &table.head.rows)
        };
        let mut body = Vec::new();
        for part in &table.bodies {
            body.extend(self.pipe_rows(table, &part.intermediate_head));
            body.extend(self.pipe_rows(table, &part.body_rows));
        }
        body.extend(self.pipe_rows(table, &table.foot.rows));
        let notes_after_rows = self.notes.len();
        let caption_inlines = crate::wiki::blocks_to_inlines(&table.caption.long);
        let caption = self.inlines(&caption_inlines, false);
        let notes_after_caption = self.notes.len();
        if notes_after_rows < notes_after_caption {
            let mut notes = self.notes[notes_after_rows..notes_after_caption].to_vec();
            notes.extend_from_slice(&self.notes[notes_before..notes_after_rows]);
            self.notes.splice(notes_before..notes_after_caption, notes);
        }
        let widths: Vec<usize> = (0..table.columns.len())
            .map(|column| {
                head.iter()
                    .chain(&body)
                    .flat_map(|row| row[column].split('\n').map(width))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let line = |row: &Vec<String>| {
            if row.is_empty() {
                return text("|  |");
            }
            // A line end in a cell starts another row of lines.
            let height = row.iter().map(|cell| cell.split('\n').count()).max();
            let mut lines = vec![String::from("|"); height.unwrap_or(1)];
            for ((cell, size), column) in row.iter().zip(&widths).zip(&table.columns) {
                let mut parts = cell.split('\n');
                for line in &mut lines {
                    let part = parts.next().unwrap_or_default();
                    let missing = size - width(part);
                    let left = match column.alignment {
                        Alignment::Right => missing,
                        Alignment::Center => missing / 2,
                        _ => 0,
                    };
                    line.push_str(&format!(
                        " {}{part}{} |",
                        " ".repeat(left),
                        " ".repeat(missing - left)
                    ));
                }
            }
            vcat(lines.iter().map(|line| text(line)))
        };
        // A table without a head has the rule only if its first column is
        // aligned.
        let aligned = table
            .columns
            .first()
            .is_some_and(|column| column.alignment != Alignment::Default);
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
        let no_rows = head.is_empty() && body.is_empty();
        let mut lines = Vec::new();
        for (index, row) in head.into_iter().enumerate() {
            lines.push(line(&row));
            if index == 0 {
                lines.push(text(&rule));
            }
        }
        if no_rows {
            lines.push(text("|--|"));
        } else if lines.is_empty() && aligned {
            lines.push(text(&rule));
        }
        lines.extend(body.iter().map(line));
        let mut whole = cat![block_attributes(&table.attr), vcat(lines), blankline()];
        if !caption_inlines.is_empty() {
            // The space stays when nothing follows it.
            whole.push(if caption.render(None).trim().is_empty() {
                cat!["^ ", nest(2, caption)]
            } else {
                hang_after_space("^", caption)
            });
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
                        // Text keeps the space it ends with.
                        cell.map_or_else(String::new, |cell| match cell.blocks.as_slice() {
                            [Block::Plain(inlines) | Block::Para(inlines)] => {
                                let end = Doc::from(Node::Text(String::new()));
                                cat![self.inlines(inlines, false), end].render(None)
                            }
                            blocks => self.blocks(blocks).chomp().render(None),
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
        if table.head.rows.is_empty() {
            rows.push(vec![Block::BulletList(Vec::new())]);
        }
        for section in row_sections(table) {
            for row in full_rows(count, section) {
                let cells = row
                    .into_iter()
                    .map(|cell| cell.map_or_else(Vec::new, |cell| cell.blocks.clone()))
                    .collect();
                rows.push(vec![Block::BulletList(cells)]);
            }
        }
        let starting_plus_bullet = self.plus_bullet;
        let marker = if starting_plus_bullet { "+" } else { "-" };
        let mut contents = Vec::new();
        for row in &rows {
            let [Block::BulletList(cells)] = row.as_slice() else {
                continue;
            };
            let bullet = if self.plus_bullet { "+" } else { "-" };
            let mut inner = Vec::new();
            for cell in cells {
                let contents = self.inner_blocks(cell).chomp();
                if is_empty_table_cell(cell) {
                    inner.push(text(&format!("{bullet} ")));
                } else {
                    inner.push(item(bullet, contents));
                }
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

    /// Adjacent text and spaces are one string, as they are one node in
    /// Djot. A hard break takes the spaces off the inline right before it.
    fn inlines(&mut self, inlines: &[Inline], paragraph_start: bool) -> Doc {
        let joined = join_wrapped_text(inlines);
        let inlines = joined.as_deref().unwrap_or(inlines);
        let mut whole = Doc::default();
        let mut run = String::new();
        for (index, inline) in inlines.iter().enumerate() {
            let before = index.checked_sub(1).map(|index| &inlines[index]);
            let after = inlines.get(index + 1);
            let breaks = matches!(after, Some(Inline::LineBreak));
            match inline {
                Inline::Str(source) => {
                    let mut around = Surroundings {
                        colon_opens: before
                            .is_none_or(|before| !matches!(before, Inline::Space | Inline::Str(_))),
                        following: String::new(),
                        before_space: matches!(after, Some(Inline::Space)),
                    };
                    for next in &inlines[index + 1..] {
                        let Inline::Str(next) = next else { break };
                        // Nothing further away makes a difference.
                        if around.following.len() >= 8 {
                            break;
                        }
                        around.following.push_str(next);
                    }
                    let source = if breaks {
                        source.trim_end_matches([' ', '\t'])
                    } else {
                        source
                    };
                    if paragraph_start
                        && index == 0
                        && source.chars().any(|ch| ch.is_control() && ch != '\n')
                    {
                        let normalized = normalize_space_after_control(source);
                        run.push_str(&escape(&normalized, around, true));
                    } else {
                        run.push_str(&escape(source, around, true));
                    }
                }
                Inline::Space if breaks => {}
                Inline::Space => run.push(' '),
                _ => {
                    whole.push(breakable(&std::mem::take(&mut run)));
                    whole.push(self.inline(inline));
                }
            }
        }
        whole.push(breakable(&run));
        whole
    }

    /// Braces are needed where the bare mark would not open or close, and
    /// for a mark inside the same mark.
    fn styled(&mut self, mark: &'static str, inner: &[Inline]) -> Doc {
        let nested = self.open_marks.contains(&mark);
        self.open_marks.push(mark);
        let contents = self.inlines(inner, false);
        self.open_marks.pop();
        // A space at either end of the contents, or a break at its end.
        let blank = |ch: char| ch == ' ' || ch == '\t';
        let opens_blank = match outer_text(inner, |inlines, printed| inlines.iter().find(printed)) {
            Some(Inline::Space) => true,
            Some(Inline::Str(text)) => text.starts_with(blank),
            _ => false,
        };
        let closes_blank = match outer_text(inner, |inlines, printed| inlines.iter().rfind(printed))
        {
            Some(Inline::Space | Inline::SoftBreak | Inline::LineBreak) => true,
            Some(Inline::Str(text)) => text.ends_with(blank),
            _ => false,
        };
        if nested || inner.is_empty() || opens_blank || closes_blank {
            cat![format!("{{{mark}"), contents, format!("{mark}}}")]
        } else {
            cat![mark, contents, mark]
        }
    }

    fn enclosed(&mut self, open: &str, inner: &[Inline], close: &str) -> Doc {
        cat![open, self.inlines(inner, false), close]
    }

    fn span(&mut self, attr: &Attr, inner: &[Inline]) -> Doc {
        if let Some(attr) = without_wrapper_marker(attr) {
            let contents = self.inlines(inner, false);
            return if attr == Attr::empty() {
                contents
            } else {
                cat![contents, attributes(&attr, None)]
            };
        }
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
            Inline::Cite(_, inner) => self.inlines(inner, false),
            Inline::Code(attr, code) => {
                cat![verbatim(code), attributes(attr, None)]
            }
            Inline::Math(MathType::InlineMath, source) => text(&format!("${}", verbatim(source))),
            Inline::Math(MathType::DisplayMath, source) => text(&format!("$${}", verbatim(source))),
            Inline::RawInline(format, source) => {
                if format == "djot" {
                    text(source)
                } else {
                    text(&format!("{}{{={format}}}", verbatim(source)))
                }
            }
            Inline::Link(attr, inner, target) => {
                {
                    let label = stringify(inner);
                    let address = target.url.strip_prefix("mailto:").unwrap_or(&target.url);
                    // The autolink itself says which class it is.
                    let autolink = if label == target.url {
                        Some((target.url.as_str(), "uri"))
                    } else if label == address {
                        Some((address, "email"))
                    } else {
                        None
                    };
                    if let Some((address, implied)) = autolink {
                        let mut attr = attr.clone();
                        attr.classes.retain(|class| class != implied);
                        let title = (!target.title.is_empty()).then_some(target.title.as_str());
                        return cat![format!("<{address}>"), attributes(&attr, title)];
                    }
                }
                let label = self.enclosed("[", inner, "]");
                if self.options.markup.reference_links {
                    let title = stringify(inner);
                    if self.headings.get(&title) == Some(&target.url) {
                        let shown = label.render(None) == format!("[{title}]");
                        let name = if shown { "" } else { title.as_str() };
                        let title = (!target.title.is_empty()).then_some(target.title.as_str());
                        return cat![label, format!("[{name}]"), attributes(attr, title)];
                    }
                }
                cat![label, self.destination(attr, target)]
            }
            Inline::Image(attr, alt, target) => {
                cat![
                    self.enclosed("![", alt, "]"),
                    self.destination(attr, target)
                ]
            }
            Inline::Note(blocks) => self.note(blocks),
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

/// The inline that `pick` finds at an end of the contents, also where a
/// wrapper is around it.
fn outer_text<'a>(
    inlines: &'a [Inline],
    pick: impl Fn(&'a [Inline], fn(&&'a Inline) -> bool) -> Option<&'a Inline>,
) -> Option<&'a Inline> {
    fn printed(inline: &&Inline) -> bool {
        !matches!(inline, Inline::Str(text) if text.is_empty())
    }
    let mut found = pick(inlines, printed);
    while let Some(Inline::Span(attr, inner)) = found
        && is_wrapper(attr)
    {
        found = pick(inner, printed);
    }
    found
}

/// Text next to each other in wrappers with the same attributes is one text.
/// `None` when nothing is joined.
fn join_wrapped_text(inlines: &[Inline]) -> Option<Vec<Inline>> {
    fn wrapped_text(inline: &Inline) -> Option<(&Attr, &Vec<Inline>)> {
        match inline {
            Inline::Span(attr, inner)
                if is_wrapper(attr)
                    && inner
                        .iter()
                        .all(|inline| matches!(inline, Inline::Str(_) | Inline::Space)) =>
            {
                Some((attr, inner))
            }
            _ => None,
        }
    }
    let joins = |left: &Inline, right: &Inline| {
        wrapped_text(left)
            .zip(wrapped_text(right))
            .is_some_and(|((left, _), (right, _))| left == right)
    };
    if !inlines.windows(2).any(|pair| joins(&pair[0], &pair[1])) {
        return None;
    }
    let mut joined: Vec<Inline> = Vec::with_capacity(inlines.len());
    for inline in inlines {
        match (joined.last_mut(), inline) {
            (Some(last), Inline::Span(_, inner)) if joins(last, inline) => {
                if let Inline::Span(_, text) = last {
                    text.extend(inner.iter().cloned());
                }
            }
            _ => joined.push(inline.clone()),
        }
    }
    Some(joined)
}

fn is_empty_table_cell(blocks: &[Block]) -> bool {
    !blocks.is_empty()
        && blocks.iter().all(|block| match block {
            Block::Plain(inlines) | Block::Para(inlines) => inlines
                .iter()
                .all(|inline| matches!(inline, Inline::Str(text) if text.is_empty())),
            _ => false,
        })
}

fn simple_table(table: &Table) -> bool {
    // A cell that the spans leave no column for is not printed.
    row_sections(table).into_iter().all(|rows| {
        full_rows(table.columns.len(), rows)
            .into_iter()
            .flatten()
            .flatten()
            .all(is_simple_cell)
    })
}

fn is_simple_cell(cell: &Cell) -> bool {
    match cell.blocks.as_slice() {
        [] => true,
        [Block::Plain(inlines) | Block::Para(inlines)] => !breaks_lines(inlines),
        _ => false,
    }
}

fn item(marker: &str, contents: Doc) -> Doc {
    if contents.is_empty() {
        text(marker)
    } else {
        hang_after_space(marker, contents)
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
/// them must be longer than any fence inside it. A heading opens a section,
/// and what is in a section does not count. A div that starts with a heading
/// of the same level ends it.
/// In lists and quotations headings open none.
fn fence_count(blocks: &[Block], outermost: bool) -> usize {
    let mut section = None;
    blocks
        .iter()
        .filter(|block| {
            if let Block::Header(level, ..) = block
                && outermost
            {
                section = Some(section.map_or(*level, |open: i64| open.min(*level)));
                return false;
            }
            if section.is_some_and(|level| ends_section(block, level)) {
                section = None;
            }
            section.is_none()
        })
        .map(|block| match block {
            Block::Div(attr, inner) if outermost && holds_sections_apart(attr, inner) => {
                1 + fence_count_in(attr, inner, outermost)
            }
            Block::Div(_, inner)
                if outermost && matches!(inner.first(), Some(Block::Header(..))) =>
            {
                if is_section(inner) {
                    0
                } else {
                    1 + fence_count(inner, outermost)
                }
            }
            // A section is written as its heading, without a fence.
            Block::Div(attr, inner)
                if !outermost
                    && attr.classes.first().is_some_and(|class| class == "section")
                    && matches!(inner.first(), Some(Block::Header(..))) =>
            {
                fence_count(inner, outermost)
            }
            // The blocks of a wrapper take its attributes instead of a fence.
            Block::Div(attr, inner) if is_wrapper(attr) => fence_count(inner, outermost),
            Block::Div(_, inner) => 1 + fence_count(inner, outermost),
            Block::Figure(_, caption, content) => {
                2 + fence_count(content, outermost) + fence_count(&caption.long, outermost)
            }
            _ => 0,
        })
        .sum()
}

/// How many fences the blocks of a div open. Pandoc does not count those in the
/// sections of a container, whose fence then closes the container.
fn fence_count_in(attr: &Attr, blocks: &[Block], outermost: bool) -> usize {
    if outermost && holds_sections_apart(attr, blocks) {
        nested_fence_count(blocks)
    } else {
        fence_count(blocks, outermost)
    }
}

/// Whether a div starts with a heading, but keeps its fence around it.
fn holds_sections_apart(attr: &Attr, blocks: &[Block]) -> bool {
    stays_container(attr) && matches!(blocks.first(), Some(Block::Header(..)))
}

/// Like [`fence_count`], but with the fences in sections.
fn nested_fence_count(blocks: &[Block]) -> usize {
    let count = |block: &Block| match block {
        Block::Div(attr, inner) => {
            let has_fence = !is_wrapper(attr) && (stays_container(attr) || !is_section(inner));
            usize::from(has_fence) + nested_fence_count(inner)
        }
        Block::Figure(_, caption, content) => {
            2 + nested_fence_count(content) + nested_fence_count(&caption.long)
        }
        _ => 0,
    };
    blocks.iter().map(count).sum()
}

/// Whether the blocks are one heading and what belongs to it.
fn is_section(blocks: &[Block]) -> bool {
    matches!(blocks, [Block::Header(level, ..), rest @ ..] if stays_in_section(*level, rest))
}

/// Backticks that no line of the source can end. The reference overlooks lines
/// with an indent, which end its fence too.
fn fence_for(source: &str) -> String {
    let marks = |line: &str| {
        let line = line.trim_start();
        line.len() - line.trim_start_matches('`').len()
    };
    let longest = source.lines().map(marks).max().unwrap_or(0);
    "`".repeat(longest.max(2) + 1)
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

fn block_attributes(attr: &Attr) -> Doc {
    let attributes = indented_attributes(attr, None, 1);
    if attributes.is_empty() {
        attributes
    } else {
        cat![attributes, cr()]
    }
}

fn attributes(attr: &Attr, title: Option<&str>) -> Doc {
    indented_attributes(attr, title, 0)
}

/// The classes with their marks. A class without a name is left out.
fn printed_classes(attr: &Attr) -> impl Iterator<Item = String> + '_ {
    let named = attr.classes.iter().filter(|class| !class.is_empty());
    named.map(|class| format!(".{class}"))
}

fn indented_attributes(attr: &Attr, title: Option<&str>, indent: usize) -> Doc {
    let quote = |value: &str| escape(value, Surroundings::default(), false);
    let mut parts = Vec::new();
    // A title among the attributes wins over the target's.
    if let Some(title) = title.filter(|_| attr.key_values.iter().all(|(key, _)| key != "title")) {
        parts.push(format!("title=\"{}\"", quote(title)));
    }
    if !attr.identifier.is_empty() {
        parts.push(format!("#{}", attr.identifier));
    }
    parts.extend(printed_classes(attr));
    for (key, value) in &attr.key_values {
        match key.as_str() {
            "class" => parts.extend(value.split_whitespace().map(|class| format!(".{class}"))),
            "id" => parts.push(format!("#{value}")),
            _ => parts.push(format!("{key}=\"{}\"", quote(value))),
        }
    }
    braced(parts, indent)
}

/// The attributes of a heading that takes some from the div around it. The
/// div's identifier wins, but the heading's own value for any other name does.
/// Each class and name is kept once.
fn heading_attributes<'a>(
    own: &'a Attr,
    identifier: &str,
    classes: impl Iterator<Item = &'a String>,
    key_values: &[(String, String)],
) -> Attr {
    let mut attr = Attr {
        identifier: if identifier.is_empty() {
            own.identifier.clone()
        } else {
            identifier.to_owned()
        },
        ..Attr::empty()
    };
    for class in own.classes.iter().chain(classes) {
        if !attr.classes.contains(class) {
            attr.classes.push(class.clone());
        }
    }
    let mut added = last_of_each(key_values);
    added.retain(|(key, _)| own.key_values.iter().all(|(other, _)| other != key));
    attr.key_values = added;
    attr.key_values.extend(roles_first(&own.key_values));
    attr
}

/// Of the attributes with one name, only the last.
fn last_of_each(key_values: &[(String, String)]) -> Vec<(String, String)> {
    let mut names = std::collections::HashSet::new();
    let mut kept = key_values
        .iter()
        .rev()
        .filter(|(key, _)| names.insert(key))
        .cloned()
        .collect::<Vec<_>>();
    kept.reverse();
    kept
}

/// The last `role` and the last `epub:type`, and then all other attributes.
fn roles_first(key_values: &[(String, String)]) -> Vec<(String, String)> {
    let (roles, others): (Vec<_>, Vec<_>) = key_values
        .iter()
        .cloned()
        .partition(|(key, _)| matches!(key.as_str(), "role" | "epub:type"));
    let mut first = last_of_each(&roles);
    first.extend(others);
    first
}

/// The names of a block's attributes, each with what it prints.
fn attribute_entries(attr: &Attr) -> Vec<(&str, Vec<String>)> {
    let quote = |value: &str| escape(value, Surroundings::default(), false);
    let id = (!attr.identifier.is_empty()).then(|| ("#", vec![format!("#{}", attr.identifier)]));
    let classes = printed_classes(attr).collect::<Vec<_>>();
    let classes = (!classes.is_empty()).then_some((".", classes));
    let pairs = attr
        .key_values
        .iter()
        .map(|(key, value)| (key.as_str(), vec![format!("{key}=\"{}\"", quote(value))]));
    id.into_iter().chain(classes).chain(pairs).collect()
}

/// The attribute line of another block inside wrappers. What a wrapper adds
/// goes to the end, except classes, which join those already there.
fn merged_attributes(own: &Attr, added: &[Attr]) -> Doc {
    let mut all = attribute_entries(own);
    for attr in added {
        // What is there already keeps the last value of each name.
        let mut names = std::collections::HashSet::new();
        all.reverse();
        all.retain(|(key, _)| names.insert(*key));
        all.reverse();
        let entries = attribute_entries(attr);
        all.retain(|(key, _)| *key == "." || entries.iter().all(|(other, _)| other != key));
        for (key, printed) in entries {
            match all
                .iter_mut()
                .find(|(other, _)| *other == "." && key == ".")
            {
                Some((_, classes)) => classes.extend(printed),
                None => all.push((key, printed)),
            }
        }
    }
    let parts = all.into_iter().flat_map(|(_, printed)| printed).collect();
    let line = braced(parts, 1);
    if line.is_empty() {
        line
    } else {
        cat![line, cr()]
    }
}

fn braced(parts: Vec<String>, indent: usize) -> Doc {
    if parts.is_empty() {
        return Doc::default();
    }
    let mut whole = Doc::default();
    for (index, part) in parts.into_iter().enumerate() {
        if index > 0 {
            whole.push(space());
        }
        whole.push(part);
    }
    whole.push("}");
    // Only the attributes of a block have an indent after a line break.
    if indent == 0 {
        cat!["{", whole]
    } else {
        cat!["{", nest(indent, whole)]
    }
}

/// Text whose single spaces may become line breaks.
/// The first space after a word may break the line; any further one is kept.
/// Text that starts with a space gets `{}` at the start of each line, which
/// counts as a word.
fn breakable(source: &str) -> Doc {
    let mut whole = Doc::default();
    for (line_index, line) in source.split('\n').enumerate() {
        if line_index > 0 {
            whole.push(Node::NewLine);
        }
        let starts_blank = line.starts_with(' ');
        if starts_blank {
            whole.push(after_break("{}"));
        }
        let mut word_before = starts_blank;
        for (index, word) in line.split(' ').enumerate() {
            if index > 0 && word_before {
                whole.push(space());
            } else if index > 0 {
                whole.push(" ");
            }
            word_before = !word.is_empty() || (index == 0 && starts_blank);
            whole.push(word);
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

fn normalize_space_after_control(source: &str) -> String {
    let mut normalized = String::with_capacity(source.len());
    let mut leading_controls = true;
    let mut has_control = false;
    for ch in source.chars() {
        if leading_controls && ch.is_control() && ch != '\n' {
            has_control = true;
            normalized.push(ch);
        } else if leading_controls && has_control && ch == ' ' {
            leading_controls = false;
        } else {
            leading_controls = false;
            normalized.push(ch);
        }
    }
    normalized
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
                (index == 0 && around.colon_opens)
                    || index > 0 && matches!(chars[index - 1], ']' | '-')
                    || next.is_some_and(|next| next != ' ')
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
        assert_eq!(
            escape("it’s — so…", Surroundings::default(), true),
            "it's --- so..."
        );
        assert_eq!(escape("--", Surroundings::default(), true), "\\--");
    }

    #[test]
    fn verbatim_text_outlasts_its_backticks() {
        assert_eq!(verbatim("a`b"), "``a`b``");
        assert_eq!(verbatim("``"), "``` `` ```");
    }
}
