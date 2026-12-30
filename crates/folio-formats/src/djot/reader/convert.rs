//! Pandoc 3.14's conversion of a djot tree into the pandoc-types model.
//!
//! Sections become `section` Divs, highlight/insert/delete become classed
//! Spans, symbols become emoji (or `symbol`) Spans, and djot attributes are
//! added to Links, Images, Spans, Code, headings, code blocks, tables and
//! Divs directly; any other node is wrapped in a Span or Div marked
//! `wrapper="1"`. Inline sequences are concatenated with pandoc-types'
//! builder rules, which merge adjacent text and spaces.
use super::ast::{
    Alignment, Block, BlockKind, Cell, Container, Inline, InlineKind, ListKind, OrderedDelim,
    OrderedStyle, SourcePos, Target,
};
use super::attr::{self, Attr};
use super::blocks::Parsed;
use crate::common::emoji::EMOJI;
use crate::repetition::{Weigh, may_copy, weigh_text};
use folio_core::model::{self as pandoc, Attr as PandocAttr};
use std::collections::HashSet;

pub(super) struct Converter<'a> {
    parsed: &'a Parsed,
    /// Footnotes being expanded, so a self-referencing note terminates.
    active_notes: HashSet<String>,
    /// The references without a definition, in the order of the text.
    pub(super) undefined: Vec<String>,
}

impl<'a> Converter<'a> {
    pub(super) fn new(parsed: &'a Parsed) -> Self {
        Self {
            parsed,
            active_notes: HashSet::new(),
            undefined: Vec::new(),
        }
    }

    pub(super) fn blocks(&mut self, blocks: &[Block]) -> Vec<pandoc::Block> {
        blocks.iter().map(|block| self.block(block)).collect()
    }

    fn block(&mut self, block: &Block) -> pandoc::Block {
        let converted = match &block.kind {
            BlockKind::Para(inlines) => pandoc::Block::Para(self.inlines(inlines)),
            BlockKind::Heading(level, inlines) => {
                pandoc::Block::Header(*level as i64, PandocAttr::empty(), self.inlines(inlines))
            }
            BlockKind::Section(blocks) => pandoc::Block::Div(
                PandocAttr {
                    classes: vec!["section".to_owned()],
                    ..PandocAttr::empty()
                },
                self.blocks(blocks),
            ),
            BlockKind::BlockQuote(blocks) => pandoc::Block::BlockQuote(self.blocks(blocks)),
            BlockKind::CodeBlock { language, text } => pandoc::Block::CodeBlock(
                PandocAttr {
                    classes: if language.is_empty() {
                        Vec::new()
                    } else {
                        vec![language.clone()]
                    },
                    ..PandocAttr::empty()
                },
                text.clone(),
            ),
            BlockKind::RawBlock { format, text } => {
                pandoc::Block::RawBlock(format.clone(), text.clone())
            }
            BlockKind::Div(blocks) => pandoc::Block::Div(PandocAttr::empty(), self.blocks(blocks)),
            BlockKind::List { kind, tight, items } => self.list(kind, *tight, items),
            BlockKind::ThematicBreak => pandoc::Block::HorizontalRule,
            BlockKind::Table { caption, rows } => self.table(caption.as_deref(), rows),
        };
        add_block_attr(converted, &with_source_pos(&block.attr, block.source_pos))
    }

    fn list(&mut self, kind: &ListKind, tight: bool, items: &[Vec<Block>]) -> pandoc::Block {
        let mut converted: Vec<Vec<pandoc::Block>> =
            items.iter().map(|item| self.blocks(item)).collect();
        if let ListKind::Definition = kind {
            let entries = converted
                .into_iter()
                .zip(items)
                .map(|(mut blocks, item)| {
                    // The term loses the attributes of its paragraph.
                    let term = match item.first().map(|block| &block.kind) {
                        Some(BlockKind::Para(_)) => match blocks.remove(0) {
                            pandoc::Block::Para(inlines) => inlines,
                            pandoc::Block::Div(_, mut wrapped) => match wrapped.pop() {
                                Some(pandoc::Block::Para(inlines)) => inlines,
                                _ => Vec::new(),
                            },
                            _ => Vec::new(),
                        },
                        _ => Vec::new(),
                    };
                    if tight {
                        blocks = blocks.into_iter().map(para_to_plain).collect();
                    }
                    (term, vec![blocks])
                })
                .collect();
            return pandoc::Block::DefinitionList(entries);
        }
        if let ListKind::Task(checked) = kind {
            for (blocks, &done) in converted.iter_mut().zip(checked) {
                let marker = if done { "[X]" } else { "[ ]" };
                match blocks.first_mut() {
                    Some(pandoc::Block::Para(inlines)) => {
                        let mut prefixed = vec![
                            pandoc::Inline::Str(marker.to_owned()),
                            pandoc::Inline::Space,
                        ];
                        prefixed.append(inlines);
                        *inlines = prefixed;
                    }
                    _ => blocks.insert(
                        0,
                        pandoc::Block::Para(vec![pandoc::Inline::Str(marker.to_owned())]),
                    ),
                }
            }
        }
        if tight {
            converted = converted
                .into_iter()
                .map(|blocks| blocks.into_iter().map(para_to_plain).collect())
                .collect();
        }
        match kind {
            ListKind::Ordered {
                style,
                delim,
                start,
            } => pandoc::Block::OrderedList(
                pandoc::ListAttributes {
                    start: *start,
                    style: match style {
                        OrderedStyle::Decimal => pandoc::ListNumberStyle::Decimal,
                        OrderedStyle::LowerAlpha => pandoc::ListNumberStyle::LowerAlpha,
                        OrderedStyle::UpperAlpha => pandoc::ListNumberStyle::UpperAlpha,
                        OrderedStyle::LowerRoman => pandoc::ListNumberStyle::LowerRoman,
                        OrderedStyle::UpperRoman => pandoc::ListNumberStyle::UpperRoman,
                    },
                    delimiter: match delim {
                        OrderedDelim::Period => pandoc::ListNumberDelimiter::Period,
                        OrderedDelim::OneParen => pandoc::ListNumberDelimiter::OneParen,
                        OrderedDelim::TwoParens => pandoc::ListNumberDelimiter::TwoParens,
                    },
                },
                converted,
            ),
            _ => pandoc::Block::BulletList(converted),
        }
    }

    fn table(&mut self, caption: Option<&[Block]>, rows: &[Vec<Cell>]) -> pandoc::Block {
        // Pandoc makes the cells plain together with the caption, which works
        // only when the caption holds nothing but bare paragraphs.
        let loose = caption.is_some_and(|blocks| {
            blocks.iter().any(|block| {
                block.source_pos.is_some()
                    || !block.attr.is_empty()
                    || !matches!(block.kind, BlockKind::Para(_))
            })
        });
        let caption = pandoc::Caption {
            short: None,
            long: caption
                .map(|blocks| self.blocks(blocks).into_iter().map(para_to_plain).collect())
                .unwrap_or_default(),
        };
        let columns = rows
            .first()
            .map(|row| {
                row.iter()
                    .map(|cell| pandoc::ColumnSpec {
                        alignment: alignment(cell.alignment),
                        width: None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let is_head = |row: &Vec<Cell>| row.first().is_some_and(|cell| cell.head);
        let (head, rest) = match rows.split_first() {
            Some((first, rest)) if is_head(first) => (self.row(first, loose), rest),
            _ => (self.row(&[], loose), rows),
        };
        let split = rest.iter().position(is_head).unwrap_or(rest.len());
        let (body_rows, headed) = rest.split_at(split);
        let mut bodies = Vec::new();
        if !body_rows.is_empty() {
            bodies.push(pandoc::TableBody {
                attr: PandocAttr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: body_rows.iter().map(|row| self.row(row, loose)).collect(),
            });
        }
        if let Some((first, remaining)) = headed.split_first() {
            bodies.push(pandoc::TableBody {
                attr: PandocAttr::empty(),
                row_head_columns: 0,
                intermediate_head: vec![self.row(first, loose)],
                body_rows: remaining.iter().map(|row| self.row(row, loose)).collect(),
            });
        }
        pandoc::Block::Table(Box::new(pandoc::Table {
            attr: PandocAttr::empty(),
            caption,
            columns,
            head: pandoc::TableHead {
                attr: PandocAttr::empty(),
                rows: vec![head],
            },
            bodies,
            foot: pandoc::TableFoot {
                attr: PandocAttr::empty(),
                rows: Vec::new(),
            },
        }))
    }

    fn row(&mut self, cells: &[Cell], loose: bool) -> pandoc::Row {
        pandoc::Row {
            attr: PandocAttr::empty(),
            cells: cells
                .iter()
                .map(|cell| pandoc::Cell {
                    attr: PandocAttr::empty(),
                    alignment: alignment(cell.alignment),
                    row_span: 1,
                    column_span: 1,
                    blocks: vec![if loose {
                        pandoc::Block::Para(self.inlines(&cell.inlines))
                    } else {
                        pandoc::Block::Plain(self.inlines(&cell.inlines))
                    }],
                })
                .collect(),
        }
    }

    pub(super) fn inlines(&mut self, inlines: &[Inline]) -> Vec<pandoc::Inline> {
        let mut out = Vec::new();
        for inline in inlines {
            let converted = self.inline(inline);
            push_all(&mut out, converted);
        }
        out
    }

    fn inline(&mut self, inline: &Inline) -> Vec<pandoc::Inline> {
        let mut node_attr = with_source_pos(&inline.attr, inline.source_pos);
        let converted = match &inline.kind {
            InlineKind::Str(text) => builder_text(text),
            InlineKind::SoftBreak => vec![pandoc::Inline::SoftBreak],
            InlineKind::HardBreak => vec![pandoc::Inline::LineBreak],
            InlineKind::NonBreakingSpace => vec![pandoc::Inline::Str("\u{a0}".to_owned())],
            InlineKind::Nested(container, children) => {
                let children = self.inlines(children);
                let classed = |class: &str, children| {
                    pandoc::Inline::Span(
                        PandocAttr {
                            classes: vec![class.to_owned()],
                            ..PandocAttr::empty()
                        },
                        children,
                    )
                };
                vec![match container {
                    Container::Emph => pandoc::Inline::Emph(children),
                    Container::Strong => pandoc::Inline::Strong(children),
                    Container::Highlight => classed("mark", children),
                    Container::Insert => classed("inserted", children),
                    Container::Delete => classed("deleted", children),
                    Container::Superscript => pandoc::Inline::Superscript(children),
                    Container::Subscript => pandoc::Inline::Subscript(children),
                    Container::Span => pandoc::Inline::Span(PandocAttr::empty(), children),
                    Container::DoubleQuoted => {
                        pandoc::Inline::Quoted(pandoc::QuoteType::DoubleQuote, children)
                    }
                    Container::SingleQuoted => {
                        pandoc::Inline::Quoted(pandoc::QuoteType::SingleQuote, children)
                    }
                }]
            }
            InlineKind::Verbatim(text) => {
                vec![pandoc::Inline::Code(PandocAttr::empty(), text.clone())]
            }
            InlineKind::Math { display, text } => vec![pandoc::Inline::Math(
                if *display {
                    pandoc::MathType::DisplayMath
                } else {
                    pandoc::MathType::InlineMath
                },
                text.clone(),
            )],
            InlineKind::RawInline { format, text } => {
                vec![pandoc::Inline::RawInline(format.clone(), text.clone())]
            }
            InlineKind::Symbol(name) => {
                if let Ok(index) = EMOJI.binary_search_by(|(alias, _)| (*alias).cmp(name.as_str()))
                {
                    // The node's own pairs come before `data-emoji`.
                    let mut attr = PandocAttr {
                        classes: vec!["emoji".to_owned()],
                        ..PandocAttr::empty()
                    };
                    attr::add_to(&mut attr, &node_attr);
                    attr.key_values
                        .push(("data-emoji".to_owned(), name.clone()));
                    let text = pandoc::Inline::Str(EMOJI[index].1.to_owned());
                    return vec![pandoc::Inline::Span(attr, vec![text])];
                }
                vec![pandoc::Inline::Span(
                    PandocAttr {
                        classes: vec!["symbol".to_owned()],
                        ..PandocAttr::empty()
                    },
                    vec![pandoc::Inline::Str(name.clone())],
                )]
            }
            InlineKind::Link(children, target) | InlineKind::Image(children, target) => {
                let url = match target {
                    Target::Direct(url) => url.clone(),
                    Target::Reference(label) => match self.lookup(label) {
                        Some((url, mut reference_attr)) => {
                            if node_attr.identifier().is_some() {
                                reference_attr.0.retain(|(key, _)| key != "id");
                            }
                            if let Some(source_pos) = inline.source_pos {
                                node_attr = inline.attr.clone();
                                node_attr.insert("data-pos", source_pos.display());
                            }
                            node_attr.merge(&reference_attr);
                            url
                        }
                        None => {
                            self.undefined.push(label.clone());
                            String::new()
                        }
                    },
                };
                let children = self.inlines(children);
                let target = pandoc::Target {
                    url,
                    title: String::new(),
                };
                vec![if matches!(inline.kind, InlineKind::Image(..)) {
                    pandoc::Inline::Image(PandocAttr::empty(), children, target)
                } else {
                    pandoc::Inline::Link(PandocAttr::empty(), children, target)
                }]
            }
            InlineKind::UrlLink(url) => vec![pandoc::Inline::Link(
                PandocAttr {
                    classes: vec!["uri".to_owned()],
                    ..PandocAttr::empty()
                },
                vec![pandoc::Inline::Str(url.clone())],
                pandoc::Target {
                    url: url.clone(),
                    title: String::new(),
                },
            )],
            InlineKind::EmailLink(email) => vec![pandoc::Inline::Link(
                PandocAttr {
                    classes: vec!["email".to_owned()],
                    ..PandocAttr::empty()
                },
                vec![pandoc::Inline::Str(email.clone())],
                pandoc::Target {
                    url: format!("mailto:{email}"),
                    title: String::new(),
                },
            )],
            InlineKind::FootnoteReference(label) => match self.parsed.footnotes.get(label) {
                Some(blocks)
                    if !self.active_notes.contains(label)
                        && may_copy(0)
                        && may_copy(
                            size_of::<pandoc::Inline>() + label.weigh() + blocks.weigh(),
                        ) =>
                {
                    self.active_notes.insert(label.clone());
                    let blocks = self.blocks(blocks);
                    self.active_notes.remove(label);
                    vec![pandoc::Inline::Note(blocks)]
                }
                _ => Vec::new(),
            },
        };
        if inline.source_pos.is_some() {
            return converted
                .into_iter()
                .flat_map(|part| add_inline_attr(vec![part], &node_attr))
                .collect();
        }
        add_inline_attr(converted, &node_attr)
    }

    fn lookup(&self, label: &str) -> Option<(String, Attr)> {
        if let Some((url, attr)) = self.parsed.references.get(label) {
            return (may_copy(0) && may_copy(url.weigh() + 2 * attr.weigh()))
                .then(|| (url.clone(), attr.clone()));
        }
        self.parsed
            .auto_references
            .get(label)
            .filter(|url| may_copy(url.len()))
            .map(|url| (url.clone(), Attr::default()))
    }
}

/// A `wrapper="1"` node with its `data-pos` value.
const WRAPPER_WEIGHT: usize =
    2 * size_of::<pandoc::Inline>() + 2 * size_of::<(String, String)>() + 40;

// Weigh only this note's own tree before conversion. References to other
// notes and to link definitions are charged when the converter follows them.
impl Weigh for Block {
    fn weigh(&self) -> usize {
        2 * size_of::<pandoc::Block>()
            + self.attr.weigh()
            + self.source_pos.map_or(0, |_| WRAPPER_WEIGHT)
            + match &self.kind {
                BlockKind::Para(inlines) | BlockKind::Heading(_, inlines) => inlines.weigh(),
                BlockKind::Section(blocks)
                | BlockKind::BlockQuote(blocks)
                | BlockKind::Div(blocks) => blocks.weigh(),
                BlockKind::CodeBlock { language, text } => language.weigh() + text.len(),
                BlockKind::RawBlock { format, text } => format.len() + text.len(),
                BlockKind::List { kind, items, .. } => {
                    let task_markers = match kind {
                        ListKind::Task(checked) => {
                            checked.len()
                                * (size_of::<pandoc::Block>() + 2 * size_of::<pandoc::Inline>() + 3)
                        }
                        _ => 0,
                    };
                    items.weigh() + task_markers
                }
                BlockKind::ThematicBreak => 0,
                BlockKind::Table { caption, rows } => {
                    size_of::<pandoc::Table>()
                        + caption.weigh()
                        + rows
                            .first()
                            .map_or(0, |row| row.len() * size_of::<pandoc::ColumnSpec>())
                        + rows
                            .iter()
                            .map(|row| {
                                size_of::<pandoc::Row>()
                                    + row
                                        .iter()
                                        .map(|cell| {
                                            size_of::<pandoc::Cell>()
                                                + size_of::<pandoc::Block>()
                                                + cell.inlines.weigh()
                                        })
                                        .sum::<usize>()
                            })
                            .sum::<usize>()
                }
            }
    }
}

impl Weigh for Inline {
    fn weigh(&self) -> usize {
        2 * size_of::<pandoc::Inline>()
            + 2 * self.attr.weigh()
            + self.source_pos.map_or(0, |_| match &self.kind {
                // Each word and each space gets a wrapper.
                InlineKind::Str(text) => {
                    (2 * text.matches(' ').count() + 1) * (WRAPPER_WEIGHT + 2 * self.attr.weigh())
                }
                _ => WRAPPER_WEIGHT,
            })
            + match &self.kind {
                InlineKind::Str(text) => weigh_text(text),
                InlineKind::Nested(_, children) => children.weigh(),
                InlineKind::Verbatim(text) | InlineKind::Math { text, .. } => text.len(),
                InlineKind::RawInline { format, text } => format.len() + text.len(),
                InlineKind::Link(children, target) | InlineKind::Image(children, target) => {
                    children.weigh()
                        + match target {
                            Target::Direct(url) => url.len(),
                            Target::Reference(_) => 0,
                        }
                }
                InlineKind::Symbol(name) => name.weigh(),
                InlineKind::UrlLink(text) | InlineKind::EmailLink(text) => {
                    2 * text.len() + "mailto:".len()
                }
                InlineKind::SoftBreak
                | InlineKind::HardBreak
                | InlineKind::NonBreakingSpace
                | InlineKind::FootnoteReference(_) => 0,
            }
    }
}

fn alignment(alignment: Alignment) -> pandoc::Alignment {
    match alignment {
        Alignment::Default => pandoc::Alignment::Default,
        Alignment::Left => pandoc::Alignment::Left,
        Alignment::Right => pandoc::Alignment::Right,
        Alignment::Center => pandoc::Alignment::Center,
    }
}

fn para_to_plain(block: pandoc::Block) -> pandoc::Block {
    match block {
        pandoc::Block::Para(inlines) => pandoc::Block::Plain(inlines),
        other => other,
    }
}

/// The attributes of a node after its source range, if that is recorded.
fn with_source_pos(attr: &Attr, source_pos: Option<SourcePos>) -> Attr {
    let Some(source_pos) = source_pos else {
        return attr.clone();
    };
    let mut placed = Attr::default();
    placed.insert("data-pos", source_pos.display());
    placed.merge(attr);
    placed
}

fn wrapper_attr(attr: &Attr) -> PandocAttr {
    let mut base = PandocAttr {
        key_values: vec![("wrapper".to_owned(), "1".to_owned())],
        ..PandocAttr::empty()
    };
    attr::add_to(&mut base, attr);
    base
}

fn add_block_attr(block: pandoc::Block, attr: &Attr) -> pandoc::Block {
    if attr.is_empty() {
        return block;
    }
    match block {
        pandoc::Block::Header(level, mut base, inlines) => {
            attr::add_to(&mut base, attr);
            pandoc::Block::Header(level, base, inlines)
        }
        pandoc::Block::CodeBlock(mut base, text) => {
            attr::add_to(&mut base, attr);
            pandoc::Block::CodeBlock(base, text)
        }
        pandoc::Block::Div(mut base, blocks) => {
            attr::add_to(&mut base, attr);
            pandoc::Block::Div(base, blocks)
        }
        pandoc::Block::Table(mut table) => {
            attr::add_to(&mut table.attr, attr);
            pandoc::Block::Table(table)
        }
        other => pandoc::Block::Div(wrapper_attr(attr), vec![other]),
    }
}

fn add_inline_attr(inlines: Vec<pandoc::Inline>, attr: &Attr) -> Vec<pandoc::Inline> {
    if attr.is_empty() || inlines.is_empty() {
        return inlines;
    }
    if inlines.len() > 1 {
        return vec![pandoc::Inline::Span(wrapper_attr(attr), inlines)];
    }
    let inline = inlines.into_iter().next().expect("one inline");
    vec![match inline {
        pandoc::Inline::Link(mut base, children, target) => {
            attr::add_to(&mut base, attr);
            pandoc::Inline::Link(base, children, target)
        }
        pandoc::Inline::Image(mut base, children, target) => {
            attr::add_to(&mut base, attr);
            pandoc::Inline::Image(base, children, target)
        }
        pandoc::Inline::Span(mut base, children) => {
            attr::add_to(&mut base, attr);
            pandoc::Inline::Span(base, children)
        }
        pandoc::Inline::Code(mut base, text) => {
            attr::add_to(&mut base, attr);
            pandoc::Inline::Code(base, text)
        }
        other => pandoc::Inline::Span(wrapper_attr(attr), vec![other]),
    }]
}

/// pandoc-types' `text`: runs of spaces, tabs and newlines become `Space`
/// (`SoftBreak` when they contain a newline); everything else is `Str`.
fn builder_text(text: &str) -> Vec<pandoc::Inline> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut space: Option<bool> = None;
    for ch in text.chars() {
        let is_space = matches!(ch, ' ' | '\t' | '\n' | '\r');
        if is_space {
            if !word.is_empty() {
                out.push(pandoc::Inline::Str(std::mem::take(&mut word)));
            }
            let newline = matches!(ch, '\n' | '\r');
            space = Some(space.unwrap_or(false) || newline);
        } else {
            if let Some(newline) = space.take() {
                out.push(if newline {
                    pandoc::Inline::SoftBreak
                } else {
                    pandoc::Inline::Space
                });
            }
            word.push(ch);
        }
    }
    if !word.is_empty() {
        out.push(pandoc::Inline::Str(word));
    }
    if let Some(newline) = space {
        out.push(if newline {
            pandoc::Inline::SoftBreak
        } else {
            pandoc::Inline::Space
        });
    }
    out
}

/// Append with pandoc-types' `Inlines` semigroup, which melds the two
/// inlines meeting at the boundary.
fn push_all(out: &mut Vec<pandoc::Inline>, inlines: Vec<pandoc::Inline>) {
    use pandoc::Inline as I;
    let mut iter = inlines.into_iter();
    let Some(first) = iter.next() else {
        return;
    };
    match out.pop() {
        None => out.push(first),
        Some(last) => match (last, first) {
            (I::Space, I::Space) => out.push(I::Space),
            (I::Space, I::SoftBreak) | (I::SoftBreak, I::Space) | (I::SoftBreak, I::SoftBreak) => {
                out.push(I::SoftBreak)
            }
            (I::Space | I::SoftBreak, I::LineBreak) | (I::LineBreak, I::Space | I::SoftBreak) => {
                out.push(I::LineBreak)
            }
            (I::Str(mut a), I::Str(b)) => {
                a.push_str(&b);
                out.push(I::Str(a));
            }
            (I::Emph(mut a), I::Emph(b)) => {
                a.extend(b);
                out.push(I::Emph(a));
            }
            (I::Strong(mut a), I::Strong(b)) => {
                a.extend(b);
                out.push(I::Strong(a));
            }
            (I::Subscript(mut a), I::Subscript(b)) => {
                a.extend(b);
                out.push(I::Subscript(a));
            }
            (I::Superscript(mut a), I::Superscript(b)) => {
                a.extend(b);
                out.push(I::Superscript(a));
            }
            (I::Strikeout(mut a), I::Strikeout(b)) => {
                a.extend(b);
                out.push(I::Strikeout(a));
            }
            (last, first) => {
                out.push(last);
                out.push(first);
            }
        },
    }
    out.extend(iter);
}
