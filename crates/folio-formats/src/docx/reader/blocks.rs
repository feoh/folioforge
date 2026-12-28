//! Paragraphs, tables and the lists, captions and quotations built from them.
use super::{
    super::xml::{Element, Node},
    Converter,
    inlines::{combine, extend, settle, trim},
    parts::{Indentation, read_numbering_reference},
};
use crate::{registry::TrackChanges, table_fill::may_fill, xml_doc::blocks_to_inlines};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, ListAttributes, Row, Table,
    TableBody, TableFoot, TableHead,
};

const QUOTE_STYLES: [&str; 5] = [
    "quote",
    "block text",
    "block quote",
    "block quotation",
    "intense quote",
];
const CODE_STYLES: [&str; 3] = ["source code", "sourcecode", "source_code"];
const CAPTION_STYLES: [&str; 3] = ["caption", "table caption", "image caption"];
const TERM_STYLE: &str = "definition term";
const DEFINITION_STYLE: &str = "definition";
/// Usable width of a letter page with one-inch margins, in twentieths of a point.
const DEFAULT_TEXT_WIDTH: i64 = 9360;
/// Pandoc takes this much per column gap off the text width.
const COLUMN_GAP: i64 = 10;
const MAX_TABLE_COLUMNS: i64 = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
enum ListKind {
    Bullet,
    Ordered(ListAttributes),
}

#[derive(Clone, Debug)]
struct ListPosition {
    level: i64,
    /// Items are in one list when their numbering definition is the same.
    definition: String,
    kind: ListKind,
    /// The box that a task list shows as its bullet.
    task_box: Option<char>,
}

/// How a paragraph is numbered.
enum Number {
    None,
    /// Not numbered, but indented like the text of an open list item.
    Resumed(ListPosition),
    /// Numbered by a list that the package does not define.
    Unknown,
    /// Position in the list and the indentation its level asks for.
    Item(ListPosition, Option<i64>),
}

impl Number {
    fn is_free(&self) -> bool {
        matches!(self, Self::None | Self::Resumed(_))
    }
}

/// A converted paragraph or table before its neighbors are looked at.
#[derive(Debug)]
enum Piece {
    Item(ListPosition, Vec<Block>),
    /// Belongs to the list item before it at this level, if there is one.
    Continuation(Option<ListPosition>, Vec<Block>),
    Term(Vec<Block>),
    Definition(Vec<Block>),
    Caption(Vec<Block>),
    Block(Block),

    /// Keeps what surrounds a removed paragraph from being joined.
    Nothing,
    /// A paragraph that holds one image and nothing else.
    Image(Block),
}

/// Indentation of the open list items, outermost first.
#[derive(Clone, Default)]
pub(super) struct ListContext(Vec<(ListPosition, Option<i64>)>);

impl ListContext {
    fn enter(&mut self, position: ListPosition, indentation: Option<i64>) {
        self.0.retain(|(open, _)| open.level < position.level);
        self.0.push((position, indentation));
    }

    /// The item a paragraph with this indentation goes on with; items nested
    /// deeper are closed.
    fn resume(&mut self, indentation: Option<i64>) -> Option<ListPosition> {
        let indentation = indentation?;
        let index = self
            .0
            .iter()
            .rposition(|(_, open)| *open == Some(indentation))?;
        self.0.truncate(index + 1);
        self.0.last().map(|(position, _)| position.clone())
    }
}

fn is_named(name: &str, names: &[&str]) -> bool {
    names.iter().any(|other| name.eq_ignore_ascii_case(other))
}

fn heading_level(name: &str) -> Option<i64> {
    let prefix = name.get(..8)?;
    if !prefix.eq_ignore_ascii_case("heading ") {
        return None;
    }
    name[8..].parse().ok().filter(|level| *level > 0)
}

fn class_attr(name: &str) -> Attr {
    Attr {
        classes: vec![name.replace(' ', "-")],
        ..Attr::empty()
    }
}

fn is_sole_image(content: &[Inline]) -> bool {
    matches!(content, [Inline::Image(..)])
}

impl Converter<'_> {
    /// The text of a note, where Pandoc reads list items as plain paragraphs.
    pub(super) fn note_body(&mut self, content: &[&Element]) -> Vec<Block> {
        let mut pieces = Vec::new();
        self.pieces(content, &mut pieces);
        if let Some(waiting) = self.merged_paragraph.take() {
            pieces.push(Piece::Block(Block::Para(waiting)));
        }
        let pieces = pieces
            .into_iter()
            .flat_map(|piece| match piece {
                Piece::Item(_, blocks) | Piece::Continuation(_, blocks) => {
                    blocks.into_iter().map(Piece::Block).collect()
                }
                Piece::Caption(blocks) => blocks.into_iter().map(Piece::Block).collect(),
                Piece::Image(block) => vec![Piece::Block(block)],
                other => vec![other],
            })
            .collect();
        assemble(pieces, self.options.empty_paragraphs)
    }

    /// The text of a comment, one line for each of its paragraphs, and whether
    /// it holds anything but paragraphs.
    pub(super) fn comment_body(&mut self, content: &[&Element]) -> (Vec<Inline>, bool) {
        let mut pieces = Vec::new();
        self.pieces(content, &mut pieces);
        let mut blocks = Vec::new();
        for piece in pieces {
            // An empty list item still takes up a line.
            let is_item = matches!(piece, Piece::Item(..));
            let content = match piece {
                Piece::Item(_, content)
                | Piece::Continuation(_, content)
                | Piece::Caption(content)
                | Piece::Term(content)
                | Piece::Definition(content) => content,
                Piece::Block(block) | Piece::Image(block) => vec![block],
                Piece::Nothing => vec![],
            };
            for block in content {
                if is_item || !is_empty_paragraph(&block) {
                    push_block(&mut blocks, block);
                }
            }
        }
        let is_text = |block: &Block| matches!(block, Block::Para(_) | Block::Plain(_));
        (blocks_to_inlines(&blocks), !blocks.iter().all(is_text))
    }

    pub(super) fn body(&mut self, content: &[&Element]) -> Vec<Block> {
        let mut pieces = Vec::new();
        self.pieces(content, &mut pieces);
        assemble(attach_captions(pieces), self.options.empty_paragraphs)
    }

    fn pieces(&mut self, content: &[&Element], pieces: &mut Vec<Piece>) {
        let mut content = content.iter().peekable();
        while let Some(element) = content.next() {
            if element.name == "w:p" {
                // Pandoc reads a table before its caption, which decides where
                // the text of a deleted paragraph mark goes.
                if self.is_caption(element)
                    && let Some(table) = content.next_if(|next| next.name == "w:tbl")
                {
                    let table = self.table(table);
                    self.paragraph(element, pieces);
                    if let Some(table) = table {
                        self.lists = ListContext::default();
                        pieces.push(Piece::Block(table));
                    }
                    continue;
                }
                self.paragraph(element, pieces);
            } else if element.name == "w:tbl" {
                if let Some(table) = self.table(element) {
                    self.lists = ListContext::default();
                    pieces.push(Piece::Block(table));
                }
            }
        }
    }

    fn is_caption(&self, paragraph: &Element) -> bool {
        paragraph
            .child("w:pPr")
            .and_then(|properties| properties.child_val("w:pStyle"))
            .and_then(|id| self.parts.styles.paragraph_name(id))
            .is_some_and(|name| is_named(name, &CAPTION_STYLES))
    }

    fn paragraph(&mut self, element: &Element, pieces: &mut Vec<Piece>) {
        let properties = element.child("w:pPr");
        if Self::is_horizontal_rule(element) {
            self.lists = ListContext::default();
            pieces.push(Piece::Block(Block::HorizontalRule));
            return;
        }
        let mut split = false;
        let mut part = Vec::new();
        for child in &element.children {
            let Node::Element(child) = child else {
                continue;
            };
            let boxes = text_boxes(child);
            if boxes.is_empty() {
                part.push(child);
                continue;
            }
            if part.iter().any(|child| child.name != "w:pPr") {
                self.paragraph_part(properties, &part, false, pieces);
            }
            split = true;
            part.clear();
            for text_box in boxes {
                self.pieces(&unwrap_content_controls(text_box), pieces);
            }
        }
        if !split || !part.is_empty() {
            self.paragraph_part(properties, &part, true, pieces);
        }
    }

    fn paragraph_part(
        &mut self,
        properties: Option<&Element>,
        children: &[&Element],
        ends_paragraph: bool,
        pieces: &mut Vec<Piece>,
    ) {
        let style_id = properties.and_then(|properties| properties.child_val("w:pStyle"));
        let style_name = style_id
            .and_then(|id| self.parts.styles.paragraph_name(id))
            .unwrap_or_default()
            .to_owned();
        let ancestry = style_id
            .map(|id| {
                self.parts
                    .styles
                    .paragraph_names(id)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let first_piece = pieces.len();
        let heading = ancestry
            .iter()
            .find_map(|name| heading_level(name).map(|level| (level, name == &style_name)));

        // Numbers are given out in reading order, so before any note inside.
        let number = self.next_number(properties, style_id);

        if heading.is_none() && ancestry.iter().any(|name| is_named(name, &CODE_STYLES)) {
            let code = self.code_text(children);
            let is_removed = properties
                .and_then(|properties| properties.child("w:rPr"))
                .is_some_and(|mark| mark.child("w:del").is_some());
            if code.is_empty() && is_removed && children.is_empty() {
                return;
            }
            let block = Block::CodeBlock(Attr::empty(), code);
            self.place(properties, style_id, number, vec![block], pieces);
            self.bottom_rule(properties, first_piece, pieces);
            return;
        }

        let unnumbered;
        let children = if is_named(&style_name, &CAPTION_STYLES) {
            unnumbered = without_caption_number(children);
            unnumbered.as_slice()
        } else {
            children
        };
        let mut content = self.inlines(children);
        self.flush_fields(&mut content);

        let is_image = is_sole_image(&content) && !Self::has_bottom_rule(properties);
        if heading.is_none() {
            settle(&mut content);
            trim(&mut content);
        }
        let mut merges_into_next = false;
        if heading.is_none()
            && let Some(mark) = properties
                .and_then(|properties| properties.child("w:rPr"))
                .filter(|_| ends_paragraph)
        {
            let revision = [
                ("w:ins", "paragraph-insertion", TrackChanges::Reject),
                ("w:moveTo", "paragraph-insertion", TrackChanges::Reject),
                ("w:del", "paragraph-deletion", TrackChanges::Accept),
                ("w:moveFrom", "paragraph-deletion", TrackChanges::Accept),
            ]
            .into_iter()
            .find_map(|(name, class, merges)| Some((class, merges, mark.child(name)?)));
            if let Some((class, merges, revision)) = revision {
                if self.options.track_changes == TrackChanges::All {
                    if content.is_empty() && number.is_free() {
                        return;
                    }
                    if !content.is_empty() {
                        content.push(Inline::Span(super::revision_attr(class, revision), vec![]));
                    }
                } else if merges == self.options.track_changes {
                    let merged = std::mem::take(&mut content);
                    content = self.joined_to_previous(merged);
                    self.merged_paragraph = Some(std::mem::take(&mut content));
                    merges_into_next = true;
                }
            }
        }
        if heading.is_none() && !merges_into_next {
            content = self.joined_to_previous(content);
        }
        if self.pending_drop_cap(properties, &mut content) {
            return;
        }

        if let Some((level, direct)) = heading {
            settle(&mut content);
            let mut attr = if direct {
                Attr::empty()
            } else {
                class_attr(&style_name)
            };
            self.identify_heading(&mut attr, &mut content);
            content.shrink_to_fit();
            self.lists = ListContext::default();
            pieces.push(Piece::Block(Block::Header(level, attr, content)));
            return;
        }

        let is_empty = content.is_empty();
        if let Number::Item(
            ListPosition {
                task_box: Some(task_box),
                ..
            },
            _,
        ) = &number
            && !is_empty
        {
            content.splice(0..0, [Inline::Str(task_box.to_string()), Inline::Space]);
        }

        content.shrink_to_fit();
        let is_compact = style_name.eq_ignore_ascii_case("compact");
        let block = if is_compact && !is_empty {
            Block::Plain(content)
        } else {
            Block::Para(content)
        };
        let mut blocks = vec![block];
        if is_compact && is_empty {
            // Only paragraphs count as empty ones to keep, not plain text.
            blocks.clear();
        }
        if ancestry.iter().any(|name| is_named(name, &QUOTE_STYLES)) {
            blocks = vec![Block::BlockQuote(blocks)];
        }

        if is_named(&style_name, &CAPTION_STYLES)
            && !Self::has_bottom_rule(properties)
            && number.is_free()
        {
            self.lists = ListContext::default();
            blocks.retain(|block| !is_empty_paragraph(block));
            let blocks = self.indented(properties, style_id, blocks);
            pieces.push(Piece::Caption(blocks));
            return;
        }
        if is_named(&style_name, &[TERM_STYLE, DEFINITION_STYLE])
            && number.is_free()
            && (!is_empty || self.options.empty_paragraphs)
        {
            self.lists = ListContext::default();
            if style_name.eq_ignore_ascii_case(TERM_STYLE) {
                let blocks = self.indented(properties, style_id, blocks);
                pieces.push(Piece::Term(blocks));
            } else {
                let blocks = self.indented(properties, style_id, blocks);
                pieces.push(Piece::Definition(blocks));
            }
            self.bottom_rule(properties, first_piece, pieces);
            return;
        }
        if merges_into_next && number.is_free() && blocks.iter().all(is_empty_paragraph) {
            pieces.push(Piece::Nothing);
            return;
        }
        if !(is_empty && Self::has_bottom_rule(properties) && matches!(number, Number::None)) {
            self.place(properties, style_id, number, blocks, pieces);
        }
        if is_image
            && matches!(pieces.last(), Some(Piece::Block(_)))
            && let Some(Piece::Block(block)) = pieces.pop()
        {
            pieces.push(Piece::Image(block));
        }
        self.bottom_rule(properties, first_piece, pieces);
    }

    /// Add the line under a paragraph, whose own pieces start at `first`.
    fn bottom_rule(&mut self, properties: Option<&Element>, first: usize, pieces: &mut Vec<Piece>) {
        if !Self::has_bottom_rule(properties) {
            return;
        }
        let rule = Block::HorizontalRule;
        match pieces.get_mut(first) {
            Some(Piece::Item(_, blocks) | Piece::Continuation(_, blocks)) => blocks.push(rule),
            _ => {
                self.lists = ListContext::default();
                pieces.push(Piece::Block(rule));
            }
        }
    }

    /// A line under a paragraph, but not a box around it, separates sections.
    fn has_bottom_rule(properties: Option<&Element>) -> bool {
        properties
            .and_then(|properties| properties.child("w:pBdr"))
            .is_some_and(|borders| {
                borders.child("w:bottom").is_some()
                    && !["w:top", "w:left", "w:right"]
                        .iter()
                        .any(|side| borders.child(side).is_some())
            })
    }

    /// Text put after what a removed paragraph mark left waiting.
    fn joined_to_previous(&mut self, content: Vec<Inline>) -> Vec<Inline> {
        match self.merged_paragraph.take() {
            Some(waiting) if waiting.is_empty() => content,
            Some(mut waiting) => {
                extend(&mut waiting, vec![Inline::Space]);
                combine(&mut waiting, content);
                waiting
            }
            None => content,
        }
    }

    fn custom_style(&self, style_id: Option<&str>, blocks: Vec<Block>) -> Vec<Block> {
        let name = style_id
            .and_then(|id| self.parts.styles.paragraph_name(id))
            .unwrap_or_default();
        const PLAIN_STYLES: [&str; 5] = ["", "normal", "compact", "definition", "definition term"];
        if !self.options.styles
            || is_named(name, &PLAIN_STYLES)
            || blocks.iter().all(is_empty_paragraph)
        {
            return blocks;
        }
        vec![Block::Div(super::custom_style_attr(name), blocks)]
    }

    /// Numbering that applies to a paragraph: its own, else its style's.
    pub(super) fn numbering_of(
        &self,
        properties: Option<&Element>,
        style_id: Option<&str>,
    ) -> Option<(String, u32)> {
        let direct = properties.and_then(read_numbering_reference);
        if let Some((Some(number), level)) = direct {
            return Some((number, level.unwrap_or(0)));
        }
        self.parts.styles.paragraph_numbering(style_id?)
    }

    /// Put a paragraph's blocks in its list item, or quote it when indented.
    fn place(
        &mut self,
        properties: Option<&Element>,
        style_id: Option<&str>,
        number: Number,
        blocks: Vec<Block>,
        pieces: &mut Vec<Piece>,
    ) {
        let own = properties.map(Indentation::read).unwrap_or_default();
        if matches!(number, Number::None) {
            let is_empty = blocks
                .iter()
                .all(|block| matches!(block, Block::Para(content) | Block::Plain(content) if content.is_empty()));
            if !is_empty || self.options.empty_paragraphs {
                self.lists = ListContext::default();
            }
            let blocks = self.indented(properties, style_id, blocks);
            pieces.extend(blocks.into_iter().map(Piece::Block));
            return;
        }
        let blocks = self.custom_style(style_id, blocks);
        let blocks = match style_id.and_then(|id| self.parts.styles.paragraph_name(id)) {
            Some(name)
                if is_named(name, &[TERM_STYLE, DEFINITION_STYLE])
                    && !blocks.iter().all(is_empty_paragraph) =>
            {
                vec![Block::Div(class_attr(name), blocks)]
            }
            _ => blocks,
        };
        match number {
            Number::Item(position, indentation) => {
                self.lists.enter(position.clone(), own.left.or(indentation));
                pieces.push(Piece::Item(position, blocks));
            }
            Number::Resumed(position) => {
                pieces.push(Piece::Continuation(Some(position), blocks));
            }
            Number::None | Number::Unknown => pieces.push(Piece::Continuation(None, blocks)),
        }
    }

    /// Take the next number of the list a paragraph belongs to.
    fn next_number(&mut self, properties: Option<&Element>, style_id: Option<&str>) -> Number {
        let Some((number, level)) = self.numbering_of(properties, style_id) else {
            let own = properties.map(Indentation::read).unwrap_or_default();
            let style = style_id
                .map(|id| self.parts.styles.paragraph_indentation(id))
                .unwrap_or_default();
            return match self.lists.resume(own.left.or(style.left)) {
                Some(position) => Number::Resumed(position),
                None => Number::None,
            };
        };
        let Some(resolved) = self.parts.numbering.level(&number, level) else {
            return Number::Unknown;
        };
        let definition = resolved.abstract_id.to_owned();
        let first = resolved.level.start;
        self.list_counters.retain(|(_, depth), _| *depth <= level);
        let counter = self
            .list_counters
            .entry((definition.clone(), level))
            .and_modify(|value| *value = value.saturating_add(1))
            .or_insert(first);
        if let Some(restart) = resolved.restart {
            *counter = restart;
        }
        let kind = match resolved.level.marker(level) {
            None => ListKind::Bullet,
            Some((style, delimiter)) => ListKind::Ordered(ListAttributes {
                start: *counter,
                style,
                delimiter,
            }),
        };
        let position = ListPosition {
            level: i64::from(level),
            definition,
            kind,
            task_box: match resolved.level.text.as_str() {
                "☐" if kind == ListKind::Bullet => Some('☐'),
                "☒" if kind == ListKind::Bullet => Some('☒'),
                _ => None,
            },
        };
        Number::Item(position, resolved.level.indentation.left)
    }

    /// Quote a paragraph that is indented further than its style asks for.
    fn indented(
        &self,
        properties: Option<&Element>,
        style_id: Option<&str>,
        blocks: Vec<Block>,
    ) -> Vec<Block> {
        let own = properties.map(Indentation::read).unwrap_or_default();
        let Some(left) = own.left else {
            return self.custom_style(style_id, blocks);
        };
        let style = style_id
            .map(|id| self.parts.styles.paragraph_indentation(id))
            .unwrap_or_default();
        let hanging = own.hanging.or(style.hanging).unwrap_or(0);
        if left.saturating_sub(hanging) > style.left.unwrap_or(0) {
            self.custom_style(style_id, vec![Block::BlockQuote(blocks)])
        } else {
            self.custom_style(style_id, blocks)
        }
    }

    /// A drop capital is a paragraph of its own that starts the next one.
    fn pending_drop_cap(
        &mut self,
        properties: Option<&Element>,
        content: &mut Vec<Inline>,
    ) -> bool {
        let is_drop_cap = properties
            .and_then(|properties| properties.child("w:framePr"))
            .and_then(|frame| frame.attr("w:dropCap"))
            .is_some_and(|value| value != "none");
        if is_drop_cap {
            let mut held = std::mem::take(&mut self.drop_cap);
            combine(&mut held, std::mem::take(content));
            self.drop_cap = held;
            return true;
        }
        if !self.drop_cap.is_empty() {
            let mut joined = std::mem::take(&mut self.drop_cap);
            combine(&mut joined, std::mem::take(content));
            *content = joined;
        }
        false
    }

    fn table(&mut self, element: &Element) -> Option<Block> {
        let grid = element
            .child("w:tblGrid")
            .map(|grid| {
                grid.elements()
                    .filter(|column| column.name == "w:gridCol")
                    .map(|column| {
                        column
                            .attr("w:w")
                            .and_then(|width| width.parse::<i64>().ok())
                            .unwrap_or(0)
                            .max(0)
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut rows = Vec::new();
        self.table_rows(element, &mut rows);
        if rows.is_empty() {
            return None;
        }
        merge_reach(&mut rows);
        let properties = element.child("w:tblPr");

        let mut head = Vec::new();
        let mut body = Vec::new();
        // Everything down to the first marked row is head, and so is any
        // marked row after it.
        let leading = if properties.is_some_and(looks_like_first_row_heads) {
            1
        } else {
            rows.iter()
                .position(|row| row.is_header)
                .map_or(0, |index| index + 1)
        };
        for (index, row) in rows.into_iter().enumerate() {
            if index < leading || row.is_header {
                head.push(row);
            } else {
                body.push(row);
            }
        }
        let reach = head
            .iter()
            .enumerate()
            .map(|(index, row)| index as i64 + row.reach)
            .max()
            .unwrap_or(0);
        let missing = usize::try_from(reach)
            .unwrap_or(0)
            .saturating_sub(head.len());
        head.extend(body.drain(..missing.min(body.len())));
        resolve_vertical_merges(&mut head);
        resolve_vertical_merges(&mut body);
        let shape = body.first().or(head.first())?;
        let mut alignments = shape.columns.clone();
        if !grid.is_empty() {
            alignments.truncate(grid.len());
        }
        if !may_fill(head.len() + body.len(), alignments.len()) {
            return None;
        }
        let mut head = fit_rows(head, alignments.len());
        let mut body = fit_rows(body, alignments.len());
        let is_simple = |cell: &Cell| match cell.blocks.as_slice() {
            [] => true,
            [Block::Para(content) | Block::Plain(content)] => {
                content.iter().all(|inline| match inline {
                    Inline::Note(blocks) => {
                        matches!(blocks.as_slice(), [] | [Block::Para(_) | Block::Plain(_)])
                    }
                    _ => true,
                })
            }
            _ => false,
        };
        let mut rows = head.iter().chain(&body);
        if rows.all(|row| row.cells.iter().all(is_simple)) {
            for cell in head
                .iter_mut()
                .chain(&mut body)
                .flat_map(|row| &mut row.cells)
            {
                if let Some(Block::Para(content)) = cell.blocks.first_mut() {
                    let mut content = std::mem::take(content);
                    for inline in &mut content {
                        if let Inline::Note(blocks) = inline
                            && let Some(Block::Plain(text)) = blocks.first_mut()
                        {
                            *blocks = vec![Block::Para(std::mem::take(text))];
                        }
                    }
                    cell.blocks = vec![Block::Plain(content)];
                }
            }
        }
        let widths = relative_widths(&grid);
        let columns = alignments
            .iter()
            .enumerate()
            .map(|(index, alignment)| ColumnSpec {
                alignment: *alignment,
                width: widths.get(index).copied().flatten(),
            })
            .collect::<Vec<_>>();

        let description = properties
            .map(|properties| {
                ["w:tblCaption", "w:tblDescription"]
                    .iter()
                    .filter_map(|name| properties.child_val(name))
                    .collect::<String>()
            })
            .unwrap_or_default();
        let description = super::inlines::text(&description);
        let mut attr = Attr::empty();
        if self.options.styles
            && let Some(style) =
                properties.and_then(|properties| properties.child_val("w:tblStyle"))
        {
            attr = super::custom_style_attr(style);
        }
        Some(Block::Table(Box::new(Table {
            attr,
            caption: Caption {
                short: (!description.is_empty()).then(|| description.clone()),
                long: if description.is_empty() {
                    vec![]
                } else {
                    vec![Block::Plain(description)]
                },
            },
            head: TableHead {
                attr: Attr::empty(),
                rows: head,
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: vec![],
                body_rows: body,
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: vec![],
            },
            columns,
        })))
    }

    pub(super) fn is_heading(&self, style_id: Option<&str>) -> bool {
        style_id.is_some_and(|id| {
            self.parts
                .styles
                .paragraph_names(id)
                .any(|name| heading_level(name).is_some())
        })
    }

    /// A cell is aligned like its first paragraph, unless that is a heading or
    /// a list item.
    fn cell_alignment(&self, content: &[&Element]) -> Alignment {
        let properties = content
            .iter()
            .find(|element| matches!(element.name.as_str(), "w:p" | "w:tbl"))
            .and_then(|element| element.child("w:pPr"));
        let style_id = properties.and_then(|properties| properties.child_val("w:pStyle"));
        if self.is_heading(style_id) || self.numbering_of(properties, style_id).is_some() {
            return Alignment::Default;
        }
        match properties.and_then(|properties| properties.child_val("w:jc")) {
            Some("left" | "both") => Alignment::Left,
            Some("right") => Alignment::Right,
            Some("center") => Alignment::Center,
            _ => Alignment::Default,
        }
    }

    fn table_rows(&mut self, container: &Element, rows: &mut Vec<TableRow>) {
        for child in container.elements() {
            match child.name.as_str() {
                "w:tr" => {
                    let properties = child.child("w:trPr");
                    let mut row = TableRow {
                        is_header: properties.is_some_and(|properties| {
                            super::parts::toggle(properties, "w:tblHeader") == Some(true)
                        }),
                        reach: 1,
                        columns: Vec::new(),
                        cells: Vec::new(),
                    };
                    let skipped = properties
                        .and_then(|properties| properties.child_val("w:gridBefore"))
                        .and_then(|count| count.parse::<i64>().ok())
                        .unwrap_or(0)
                        .clamp(0, MAX_TABLE_COLUMNS);
                    for _ in 0..skipped {
                        row.cells.push(TableCell::blank());
                    }
                    self.table_cells(child, &mut row.cells);
                    let width: i64 = row.cells.iter().map(|cell| cell.column_span).sum();
                    if !may_fill(1, usize::try_from(width).unwrap_or(usize::MAX)) {
                        return;
                    }
                    for cell in &row.cells {
                        for _ in 0..cell.column_span {
                            row.columns.push(cell.alignment);
                        }
                    }
                    rows.push(row);
                }
                "w:sdt" => {
                    if let Some(content) = child.child("w:sdtContent") {
                        self.table_rows(content, rows);
                    }
                }
                _ => {}
            }
        }
    }

    fn table_cells(&mut self, container: &Element, cells: &mut Vec<TableCell>) {
        for child in container.elements() {
            match child.name.as_str() {
                "w:tc" => {
                    let properties = child.child("w:tcPr");
                    let column_span = properties
                        .and_then(|properties| properties.child_val("w:gridSpan"))
                        .and_then(|span| span.parse::<i64>().ok())
                        .unwrap_or(1)
                        .clamp(1, MAX_TABLE_COLUMNS);
                    let continues = properties
                        .and_then(|properties| properties.child("w:vMerge"))
                        .is_some_and(|merge| merge.attr("w:val") != Some("restart"));
                    let content = unwrap_content_controls(child);
                    let alignment = self.cell_alignment(&content);
                    cells.push(TableCell {
                        column_span,
                        row_span: 1,
                        continues,
                        alignment,
                        blocks: self.body(&content),
                    });
                }
                "w:sdt" => {
                    if let Some(content) = child.child("w:sdtContent") {
                        self.table_cells(content, cells);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Paragraphs and tables of a container, with content controls opened up.
pub(super) fn unwrap_content_controls(container: &Element) -> Vec<&Element> {
    let mut content = Vec::new();
    for child in container.elements() {
        match child.child("w:sdtContent") {
            Some(inner) if child.name == "w:sdt" => content.extend(unwrap_content_controls(inner)),
            _ => content.push(child),
        }
    }
    content
}

struct TableRow {
    is_header: bool,
    /// Rows down to the end of the longest vertical merge, this one included.
    reach: i64,
    /// Alignment of every grid column the row reaches, merged cells included.
    columns: Vec<Alignment>,
    cells: Vec<TableCell>,
}

struct TableCell {
    column_span: i64,
    row_span: i64,
    continues: bool,
    alignment: Alignment,
    blocks: Vec<Block>,
}

impl TableCell {
    fn blank() -> Self {
        Self {
            column_span: 1,
            row_span: 1,
            continues: false,
            alignment: Alignment::Default,
            blocks: vec![],
        }
    }

    fn into_cell(self, row_span: i64, column_span: i64) -> Cell {
        Cell {
            attr: Attr::empty(),
            alignment: self.alignment,
            row_span,
            column_span,
            blocks: self.blocks,
        }
    }
}

fn looks_like_first_row_heads(properties: &Element) -> bool {
    let Some(look) = properties.child("w:tblLook") else {
        return false;
    };
    match look.attr("w:firstRow") {
        Some(value) => value == "1",
        None => look
            .attr("w:val")
            .and_then(|value| u32::from_str_radix(value, 16).ok())
            .is_some_and(|bits| bits & 0x20 != 0),
    }
}

/// Note how far down each row's vertical merges go.
fn merge_reach(rows: &mut [TableRow]) {
    let mut below = std::collections::HashMap::<i64, i64>::new();
    for row in rows.iter_mut().rev() {
        let mut current = std::collections::HashMap::new();
        let mut column = 0;
        for cell in &row.cells {
            let span = below.get(&column).copied().unwrap_or(0) + 1;
            row.reach = row.reach.max(span);
            if cell.continues {
                current.extend((column..column + cell.column_span).map(|column| (column, span)));
            }
            column += cell.column_span;
        }
        below = current;
    }
}

/// Count how many rows below continue each cell, then drop the continuations.
fn resolve_vertical_merges(rows: &mut [TableRow]) {
    let mut below = std::collections::HashMap::<i64, i64>::new();
    for row in rows.iter_mut().rev() {
        let mut current = std::collections::HashMap::new();
        let mut column = 0;
        for cell in &mut row.cells {
            let merged = below.get(&column).copied().unwrap_or(0);
            cell.row_span = merged + 1;
            if cell.continues {
                let covered = column..column + cell.column_span;
                current.extend(covered.map(|column| (column, merged + 1)));
            }
            column += cell.column_span;
        }
        row.cells.retain(|cell| !cell.continues);
        below = current;
    }
}

/// Shares of the text width, scaled down when the grid is wider than that.
fn relative_widths(grid: &[i64]) -> Vec<Option<f64>> {
    let gaps = i64::try_from(grid.len().saturating_sub(1)).unwrap_or(0);
    let available = DEFAULT_TEXT_WIDTH
        .saturating_sub(gaps.saturating_mul(COLUMN_GAP))
        .max(1) as f64;
    let shares = grid.iter().map(|width| *width as f64 / available);
    let total = shares.clone().sum::<f64>().max(1.0);
    shares
        .map(|share| (share > 0.0).then_some(share / total))
        .collect()
}

/// Clip every row to the table's columns and fill up the short ones.
fn fit_rows(rows: Vec<TableRow>, columns: usize) -> Vec<Row> {
    let mut covered = vec![0_i64; columns];
    let count = rows.len();
    rows.into_iter()
        .enumerate()
        .map(|(index, row)| {
            let remaining = (count - index) as i64;
            let mut cells = Vec::new();
            let mut column = 0;
            let mut pending = row.cells.into_iter();
            while column < columns {
                if covered[column] > 0 {
                    covered[column] -= 1;
                    column += 1;
                    continue;
                }
                let cell = pending.next().unwrap_or_else(TableCell::blank);
                let column_span = covered[column..]
                    .iter()
                    .take(usize::try_from(cell.column_span).unwrap_or(1).max(1))
                    .take_while(|rows| **rows == 0)
                    .count() as i64;
                let row_span = cell.row_span.clamp(1, remaining);
                let end = column + column_span as usize;
                for rows in &mut covered[column..end] {
                    *rows = row_span - 1;
                }
                column = end;
                cells.push(cell.into_cell(row_span, column_span));
            }
            cells.shrink_to_fit();
            Row {
                attr: Attr::empty(),
                cells,
            }
        })
        .collect()
}

/// Text boxes that split the paragraph they are anchored in.
fn text_boxes(run: &Element) -> Vec<&Element> {
    let mut found = Vec::new();
    if run.name != "w:r" {
        return found;
    }
    for child in run.elements() {
        let picture = match child.name.as_str() {
            "mc:AlternateContent" => child.path(&["mc:Fallback", "w:pict"]),
            "w:pict" => Some(child),
            _ => None,
        };
        if let Some(content) = picture.and_then(|picture| picture.descendant("w:txbxContent")) {
            found.push(content);
        }
    }
    found
}

/// A caption-styled paragraph can itself be the image to caption.
fn holds_sole_image(blocks: &[Block]) -> bool {
    matches!(blocks, [Block::Para(content)] if is_sole_image(content))
}

/// Give each table and each lone image the caption paragraph next to it.
fn attach_captions(pieces: Vec<Piece>) -> Vec<Piece> {
    let is_captionable = |piece: &Piece| match piece {
        Piece::Image(_) | Piece::Block(Block::Table(_)) => true,
        Piece::Caption(blocks) => holds_sole_image(blocks),
        _ => false,
    };
    let mut output = Vec::with_capacity(pieces.len());
    let mut pieces = pieces.into_iter().peekable();
    while let Some(piece) = pieces.next() {
        let caption_follows = matches!(pieces.peek(), Some(Piece::Caption(_)));
        let piece = match piece {
            Piece::Caption(blocks) if caption_follows && holds_sole_image(&blocks) => {
                Piece::Image(blocks.into_iter().next().unwrap_or(Block::HorizontalRule))
            }
            other => other,
        };
        let captionable_follows = pieces.peek().is_some_and(is_captionable);
        let next = if (is_captionable(&piece) && caption_follows)
            || (matches!(piece, Piece::Caption(_)) && captionable_follows)
        {
            pieces.next()
        } else {
            None
        };
        match (piece, next) {
            (Piece::Caption(caption), Some(Piece::Caption(image))) => {
                output.extend(
                    image
                        .into_iter()
                        .map(|image| Piece::Block(captioned(image, caption.clone()))),
                );
            }
            (Piece::Caption(caption), Some(Piece::Block(block) | Piece::Image(block)))
            | (Piece::Block(block) | Piece::Image(block), Some(Piece::Caption(caption))) => {
                output.push(Piece::Block(captioned(block, caption)));
            }
            (Piece::Caption(caption), _) => {
                output.extend(caption.into_iter().map(Piece::Block));
            }
            (Piece::Image(block), _) => output.push(Piece::Block(block)),
            (other, _) => output.push(other),
        }
    }
    output
}

/// The image of a paragraph that holds nothing else, out of its wrappers.
fn sole_image(block: Block) -> Vec<Block> {
    match block {
        Block::Para(content) | Block::Plain(content) => vec![Block::Plain(content)],
        Block::BlockQuote(content) | Block::Div(_, content) => {
            content.into_iter().flat_map(sole_image).collect()
        }
        other => vec![other],
    }
}

fn captioned(block: Block, caption: Vec<Block>) -> Block {
    let caption = Caption {
        short: None,
        long: caption,
    };
    match block {
        Block::Table(mut table) => {
            table.caption = caption;
            Block::Table(table)
        }
        Block::Div(attr, content) => Block::Figure(
            attr,
            caption,
            content.into_iter().flat_map(sole_image).collect(),
        ),
        other => Block::Figure(Attr::empty(), caption, sole_image(other)),
    }
}

/// Build lists, definition lists and merged quotations out of the pieces.
fn assemble(pieces: Vec<Piece>, keep_empty: bool) -> Vec<Block> {
    let mut output = Vec::new();
    let mut run = Vec::new();
    let mut terms: Vec<(Vec<Inline>, Vec<Vec<Block>>)> = Vec::new();
    let mut term: Option<(Vec<Block>, Vec<Block>)> = None;

    fn close_term(
        term: &mut Option<(Vec<Block>, Vec<Block>)>,
        terms: &mut Vec<(Vec<Inline>, Vec<Vec<Block>>)>,
        output: &mut Vec<Block>,
    ) {
        match term.take() {
            Some((term, definition)) if definition.is_empty() => {
                close_terms(terms, output);
                output.push(Block::Div(class_attr("Definition Term"), term));
            }
            Some((term, definition)) => {
                let term = match term.into_iter().next() {
                    Some(Block::Para(content)) => content,
                    _ => vec![],
                };
                terms.push((term, vec![definition]));
            }
            None => {}
        }
    }
    fn close_terms(terms: &mut Vec<(Vec<Inline>, Vec<Vec<Block>>)>, output: &mut Vec<Block>) {
        if !terms.is_empty() {
            output.push(Block::DefinitionList(std::mem::take(terms)));
        }
    }

    for piece in pieces {
        if !keep_empty && matches!(&piece, Piece::Block(block) if is_empty_paragraph(block)) {
            continue;
        }
        if !matches!(
            piece,
            Piece::Item(..) | Piece::Continuation(..) | Piece::Nothing
        ) {
            flush_list(&mut run, &mut output, keep_empty);
        }
        match piece {
            Piece::Term(content) => {
                close_term(&mut term, &mut terms, &mut output);
                term = Some((content, vec![]));
            }
            Piece::Definition(blocks) => match &mut term {
                Some((_, definition)) => {
                    for block in blocks {
                        push_block(definition, block);
                    }
                }
                None => {
                    close_terms(&mut terms, &mut output);
                    output.push(Block::Div(class_attr("Definition"), blocks));
                }
            },
            Piece::Block(block) => {
                close_term(&mut term, &mut terms, &mut output);
                close_terms(&mut terms, &mut output);
                push_block(&mut output, block);
            }
            Piece::Item(..) | Piece::Continuation(..) => {
                close_term(&mut term, &mut terms, &mut output);
                close_terms(&mut terms, &mut output);
                run.push(piece);
            }
            Piece::Caption(_) | Piece::Image(_) | Piece::Nothing => {}
        }
    }
    flush_list(&mut run, &mut output, keep_empty);
    close_term(&mut term, &mut terms, &mut output);
    close_terms(&mut terms, &mut output);
    output.shrink_to_fit();
    output
}

fn is_empty_paragraph(block: &Block) -> bool {
    match block {
        Block::Para(content) | Block::Plain(content) => content.is_empty(),
        Block::BlockQuote(content) => content.iter().all(is_empty_paragraph),
        _ => false,
    }
}

/// The contents of a caption after its number, which a simple field shows. Any
/// label before the number is lost with it, but not a link target.
fn without_caption_number<'e>(children: &[&'e Element]) -> Vec<&'e Element> {
    let Some(number) = children
        .iter()
        .position(|child| child.name == "w:fldSimple")
    else {
        return children.to_vec();
    };
    let targets = children[..number]
        .iter()
        .filter(|child| child.name == "w:bookmarkStart");
    targets.chain(&children[number + 1..]).copied().collect()
}

/// Append a block, joining quotations and code that follow each other.
fn push_block(output: &mut Vec<Block>, block: Block) {
    match (output.last_mut(), block) {
        (Some(Block::BlockQuote(left)), Block::BlockQuote(right)) => left.extend(right),
        (_, block) => push_item_block(output, block),
    }
}

/// Append a block of a list item, where only code joins the code before it.
fn push_item_block(output: &mut Vec<Block>, block: Block) {
    match (output.last_mut(), block) {
        (Some(Block::CodeBlock(attr, left)), Block::CodeBlock(other, right)) if *attr == other => {
            left.push('\n');
            left.push_str(&right);
        }
        // The same code in a container that tells its style.
        (Some(Block::Div(attr, left)), Block::Div(other, right))
            if *attr == other
                && matches!(left.last(), Some(Block::CodeBlock(..)))
                && matches!(right.first(), Some(Block::CodeBlock(..))) =>
        {
            right.into_iter().for_each(|block| push_block(left, block));
        }
        (_, block) => output.push(block),
    }
}

struct ListItem {
    position: ListPosition,
    /// The item's own blocks and the lists nested in it, in order.
    blocks: Vec<Block>,
}

struct OpenList {
    items: Vec<ListItem>,
}

impl OpenList {
    fn close(self) -> Option<Block> {
        let kind = self.items.first()?.position.kind;
        let items = self
            .items
            .into_iter()
            .map(|item| item.blocks)
            .collect::<Vec<_>>();
        Some(match kind {
            ListKind::Bullet => Block::BulletList(items),
            ListKind::Ordered(attributes) => Block::OrderedList(attributes, items),
        })
    }
}

fn close_innermost(open: &mut Vec<OpenList>, output: &mut Vec<Block>) {
    let Some(block) = open.pop().and_then(OpenList::close) else {
        return;
    };
    match open.last_mut().and_then(|list| list.items.last_mut()) {
        Some(parent) => push_item_block(&mut parent.blocks, block),
        None => output.push(block),
    }
}

/// Nest a run of list items by level.
fn flush_list(run: &mut Vec<Piece>, output: &mut Vec<Block>, keep_empty: bool) {
    let mut open: Vec<OpenList> = Vec::new();
    for piece in run.drain(..) {
        match piece {
            Piece::Item(position, blocks) => {
                while let Some(item) = open.last().and_then(|list| list.items.last()) {
                    let same = item.position.level == position.level
                        && (item.position.definition == position.definition
                            || item.position.task_box.is_some() && position.task_box.is_some());
                    if item.position.level < position.level || same {
                        break;
                    }
                    close_innermost(&mut open, output);
                }
                let blocks = blocks
                    .into_iter()
                    .filter(|block| keep_empty || !is_empty_paragraph(block))
                    .collect();
                let level = position.level;
                let item = ListItem { position, blocks };
                match open.last_mut() {
                    Some(list)
                        if list
                            .items
                            .last()
                            .is_some_and(|last| last.position.level == level) =>
                    {
                        list.items.push(item);
                    }
                    _ => open.push(OpenList { items: vec![item] }),
                }
            }
            Piece::Continuation(position, blocks) => {
                if let Some(position) = position {
                    while open
                        .last()
                        .and_then(|list| list.items.last())
                        .is_some_and(|item| item.position.level > position.level)
                    {
                        close_innermost(&mut open, output);
                    }
                    // Checked and unchecked items share a list, but no
                    // definition that their continuation could resume.
                    let is_mixed = open.last().is_some_and(|list| {
                        list.items.last().is_some_and(|last| {
                            last.position.level == position.level
                                && last.position.task_box.is_some()
                                && list.items.iter().any(|item| {
                                    item.position.definition != last.position.definition
                                })
                        })
                    });
                    if is_mixed {
                        close_innermost(&mut open, output);
                    }
                    if open.is_empty() || is_mixed {
                        let item = ListItem {
                            position: ListPosition {
                                task_box: None,
                                ..position
                            },
                            blocks: vec![],
                        };
                        open.push(OpenList { items: vec![item] });
                    }
                }
                let target = match open.last_mut().and_then(|list| list.items.last_mut()) {
                    Some(item) => &mut item.blocks,
                    None => &mut *output,
                };
                for block in blocks {
                    if keep_empty || !is_empty_paragraph(&block) {
                        push_item_block(target, block);
                    }
                }
            }
            _ => {}
        }
    }
    while !open.is_empty() {
        close_innermost(&mut open, output);
    }
}
