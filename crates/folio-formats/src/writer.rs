//! Shared, dialect-neutral primitives for text writers.
//!
//! Adapters own the actual syntax and escaping rules; this module preserves
//! structure while providing traversal, line layout, list counters and note
//! collection without flattening a document to a string first.

use folio_core::model::{
    Attr, Block, Citation, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle,
    MathType, MetaValue, QuoteType, Table, Target,
};
use unicode_width::UnicodeWidthStr;

/// Writers that indent by the tab stop go no further than this, so that a few
/// nested lists cannot fill the memory with spaces.
pub(crate) const MAX_TAB_STOP: usize = 1000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EscapeContext {
    Text,
    Title,
    LinkTarget,
    Code,
    Raw,
}

/// Append text using an adapter-provided escaping policy, without allocating an
/// intermediate string. `Raw` spans bypass the policy by design.
pub fn escape_into(
    output: &mut String,
    source: &str,
    context: EscapeContext,
    mut escape: impl FnMut(EscapeContext, char, &mut String) -> bool,
) {
    if context == EscapeContext::Raw {
        output.push_str(source);
        return;
    }
    for ch in source.chars() {
        if !escape(context, ch, output) {
            output.push(ch);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InlineEnd {
    Emph,
    Underline,
    Strong,
    Strikeout,
    Superscript,
    Subscript,
    SmallCaps,
    Quoted,
    Cite,
    Link,
    Image,
    Note,
    Span,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InlineStart<'a> {
    Emph,
    Underline,
    Strong,
    Strikeout,
    Superscript,
    Subscript,
    SmallCaps,
    Quoted(QuoteType),
    Cite(&'a [Citation]),
    Link(&'a Attr, &'a Target),
    Image(&'a Attr, &'a Target),
    Note,
    Span(&'a Attr),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InlineEvent<'a> {
    Start(InlineStart<'a>),
    End(InlineEnd),
    CitationStart(&'a Citation),
    CitationEnd,
    Text(&'a str),
    Space,
    SoftBreak,
    HardBreak,
    Code(&'a Attr, &'a str),
    Math(MathType, &'a str),
    Raw(&'a str, &'a str),
}

/// Visit inline nodes in source/tree order. Nested formatting is represented by
/// paired start/end events, and code/raw payloads remain distinguishable.
pub fn walk_inlines<E>(
    inlines: &[Inline],
    visitor: &mut impl FnMut(InlineEvent<'_>) -> Result<(), E>,
) -> Result<(), E> {
    for inline in inlines {
        match inline {
            Inline::Str(text) => visitor(InlineEvent::Text(text))?,
            Inline::Space => visitor(InlineEvent::Space)?,
            Inline::SoftBreak => visitor(InlineEvent::SoftBreak)?,
            Inline::LineBreak => visitor(InlineEvent::HardBreak)?,
            Inline::Code(attr, text) => visitor(InlineEvent::Code(attr, text))?,
            Inline::Math(kind, text) => visitor(InlineEvent::Math(*kind, text))?,
            Inline::RawInline(format, text) => visitor(InlineEvent::Raw(format, text))?,
            Inline::Emph(children) => {
                walk_container(InlineStart::Emph, InlineEnd::Emph, children, visitor)?
            }
            Inline::Underline(children) => walk_container(
                InlineStart::Underline,
                InlineEnd::Underline,
                children,
                visitor,
            )?,
            Inline::Strong(children) => {
                walk_container(InlineStart::Strong, InlineEnd::Strong, children, visitor)?
            }
            Inline::Strikeout(children) => walk_container(
                InlineStart::Strikeout,
                InlineEnd::Strikeout,
                children,
                visitor,
            )?,
            Inline::Superscript(children) => walk_container(
                InlineStart::Superscript,
                InlineEnd::Superscript,
                children,
                visitor,
            )?,
            Inline::Subscript(children) => walk_container(
                InlineStart::Subscript,
                InlineEnd::Subscript,
                children,
                visitor,
            )?,
            Inline::SmallCaps(children) => walk_container(
                InlineStart::SmallCaps,
                InlineEnd::SmallCaps,
                children,
                visitor,
            )?,
            Inline::Quoted(kind, children) => walk_container(
                InlineStart::Quoted(*kind),
                InlineEnd::Quoted,
                children,
                visitor,
            )?,
            Inline::Link(attr, children, target) => {
                visitor(InlineEvent::Start(InlineStart::Link(attr, target)))?;
                walk_inlines(children, visitor)?;
                visitor(InlineEvent::End(InlineEnd::Link))?;
            }
            Inline::Image(attr, children, target) => {
                visitor(InlineEvent::Start(InlineStart::Image(attr, target)))?;
                walk_inlines(children, visitor)?;
                visitor(InlineEvent::End(InlineEnd::Image))?;
            }
            Inline::Span(attr, children) => {
                walk_container(InlineStart::Span(attr), InlineEnd::Span, children, visitor)?
            }
            Inline::Cite(citations, children) => {
                visitor(InlineEvent::Start(InlineStart::Cite(citations)))?;
                for citation in citations {
                    visitor(InlineEvent::CitationStart(citation))?;
                    walk_inlines(&citation.prefix, visitor)?;
                    walk_inlines(&citation.suffix, visitor)?;
                    visitor(InlineEvent::CitationEnd)?;
                }
                walk_inlines(children, visitor)?;
                visitor(InlineEvent::End(InlineEnd::Cite))?;
            }
            Inline::Note(blocks) => {
                visitor(InlineEvent::Start(InlineStart::Note))?;
                walk_blocks(blocks, visitor)?;
                visitor(InlineEvent::End(InlineEnd::Note))?;
            }
        }
    }
    Ok(())
}

fn walk_container<E>(
    start: InlineStart<'_>,
    end: InlineEnd,
    children: &[Inline],
    visitor: &mut impl FnMut(InlineEvent<'_>) -> Result<(), E>,
) -> Result<(), E> {
    visitor(InlineEvent::Start(start))?;
    walk_inlines(children, visitor)?;
    visitor(InlineEvent::End(end))
}

/// Traverse all inline sequences in a block tree, including captions, table
/// cells, metadata, citation affixes and inline notes.
pub fn walk_document_inlines<E>(
    document: &Document,
    visitor: &mut impl FnMut(InlineEvent<'_>) -> Result<(), E>,
) -> Result<(), E> {
    walk_blocks(&document.blocks, visitor)?;
    for value in document.metadata.values() {
        walk_meta(value, visitor)?;
    }
    Ok(())
}

pub(crate) fn walk_meta<E>(
    value: &MetaValue,
    visitor: &mut impl FnMut(InlineEvent<'_>) -> Result<(), E>,
) -> Result<(), E> {
    match value {
        MetaValue::Map(values) => {
            for value in values.values() {
                walk_meta(value, visitor)?;
            }
        }
        MetaValue::List(values) => {
            for value in values {
                walk_meta(value, visitor)?;
            }
        }
        MetaValue::Inlines(inlines) => walk_inlines(inlines, visitor)?,
        MetaValue::Blocks(blocks) => walk_blocks(blocks, visitor)?,
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
    Ok(())
}

pub(crate) fn walk_blocks<E>(
    blocks: &[Block],
    visitor: &mut impl FnMut(InlineEvent<'_>) -> Result<(), E>,
) -> Result<(), E> {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                walk_inlines(inlines, visitor)?;
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    walk_inlines(line, visitor)?;
                }
            }
            Block::BlockQuote(inner) | Block::Div(_, inner) => walk_blocks(inner, visitor)?,
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    walk_blocks(item, visitor)?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    walk_inlines(term, visitor)?;
                    for definition in definitions {
                        walk_blocks(definition, visitor)?;
                    }
                }
            }
            Block::Table(table) => walk_table(table, visitor)?,
            Block::Figure(_, caption, content) => {
                walk_caption(caption, visitor)?;
                walk_blocks(content, visitor)?;
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
    Ok(())
}

fn walk_table<E>(
    table: &Table,
    visitor: &mut impl FnMut(InlineEvent<'_>) -> Result<(), E>,
) -> Result<(), E> {
    walk_caption(&table.caption, visitor)?;
    for row in table
        .head
        .rows
        .iter()
        .chain(
            table
                .bodies
                .iter()
                .flat_map(|body| body.intermediate_head.iter().chain(body.body_rows.iter())),
        )
        .chain(table.foot.rows.iter())
    {
        for cell in &row.cells {
            walk_blocks(&cell.blocks, visitor)?;
        }
    }
    Ok(())
}

fn walk_caption<E>(
    caption: &folio_core::model::Caption,
    visitor: &mut impl FnMut(InlineEvent<'_>) -> Result<(), E>,
) -> Result<(), E> {
    if let Some(short) = &caption.short {
        walk_inlines(short, visitor)?;
    }
    walk_blocks(&caption.long, visitor)
}

/// Whether lists inside a `Div` are incremental: the `incremental` and
/// `nonincremental` classes override the enclosing setting.
pub(crate) fn div_incremental(attr: &folio_core::model::Attr, outer: bool) -> bool {
    if attr.classes.iter().any(|class| class == "incremental") {
        true
    } else if attr.classes.iter().any(|class| class == "nonincremental") {
        false
    } else {
        outer
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WrapMode {
    Auto,
    None,
    Preserve,
}

/// A message with text of a document in it, safe to show in a terminal. A
/// carriage return would let the document write over the start of the line.
pub fn terminal_message(text: &str) -> String {
    sanitize_terminal_text(&text.replace("\r\n", "\n")).replace('\r', "\u{240d}")
}

pub(crate) fn sanitize_terminal_text(text: &str) -> String {
    text.chars()
        .map(|character| match character {
            '\u{0000}'..='\u{001f}' if !matches!(character, '\n' | '\r' | '\t') => {
                char::from_u32(0x2400 + character as u32).unwrap_or('\u{fffd}')
            }
            '\u{007f}' => '\u{2421}',
            '\u{0080}'..='\u{009f}' => '\u{fffd}',
            character => character,
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PendingBreak {
    None,
    Space,
    Soft,
}

/// Line-oriented text builder. It wraps at semantic spaces/soft breaks and
/// counts terminal display cells rather than UTF-8 bytes or scalar values.
#[derive(Clone, Debug)]
pub struct WrapWriter {
    output: String,
    columns: usize,
    mode: WrapMode,
    indentation: Indentation,
    column: usize,
    line_start: bool,
    pending: PendingBreak,
}

impl WrapWriter {
    pub fn new(columns: usize, mode: WrapMode) -> Self {
        Self {
            output: String::new(),
            columns: columns.max(1),
            mode,
            indentation: Indentation::default(),
            column: 0,
            line_start: true,
            pending: PendingBreak::None,
        }
    }

    pub fn indentation(&mut self) -> &mut Indentation {
        &mut self.indentation
    }

    pub fn text(&mut self, text: &str) {
        let safe_text = sanitize_terminal_text(text);
        let text = safe_text.as_str();
        let mut chunk_start = 0;
        for (index, ch) in text.char_indices() {
            if !ch.is_whitespace() {
                continue;
            }
            if index > chunk_start {
                self.word(&text[chunk_start..index]);
            }
            if ch == '\n' {
                self.soft_break();
            } else {
                self.space();
            }
            chunk_start = index + ch.len_utf8();
        }
        if chunk_start < text.len() {
            self.word(&text[chunk_start..]);
        }
    }

    pub fn space(&mut self) {
        if self.pending == PendingBreak::None && !self.line_start {
            self.pending = PendingBreak::Space;
        }
    }

    pub fn soft_break(&mut self) {
        match self.mode {
            WrapMode::Preserve => self.newline(),
            WrapMode::Auto => self.pending = PendingBreak::Soft,
            WrapMode::None => self.space(),
        }
    }

    pub fn hard_break(&mut self) {
        self.newline();
    }

    /// Emit a terminal control sequence without affecting visible line width.
    pub fn control(&mut self, sequence: &str) {
        if self.pending == PendingBreak::Space {
            self.ensure_indent();
            self.output.push(' ');
            self.column = self.column.saturating_add(1);
            self.pending = PendingBreak::None;
        }
        self.output.push_str(sequence);
    }

    /// Emit text without wrapping, replacing terminal control bytes with
    /// visible Unicode control pictures.
    pub fn raw_text(&mut self, text: &str) {
        let safe_text = sanitize_terminal_text(text);
        self.raw(&safe_text);
    }

    /// Emit a raw span without wrapping or escaping, updating the line column
    /// after each explicit newline.
    pub fn raw(&mut self, text: &str) {
        self.pending = PendingBreak::None;
        self.ensure_indent();
        self.output.push_str(text);
        if let Some((_, tail)) = text.rsplit_once('\n') {
            self.column = UnicodeWidthStr::width(tail);
            self.line_start = tail.is_empty();
        } else {
            self.column += UnicodeWidthStr::width(text);
            self.line_start = false;
        }
    }

    pub fn finish(mut self) -> String {
        self.pending = PendingBreak::None;
        self.output
    }

    fn word(&mut self, word: &str) {
        if word.is_empty() {
            return;
        }
        let width = UnicodeWidthStr::width(word);
        match self.pending {
            PendingBreak::None => {}
            PendingBreak::Space => {
                self.ensure_indent();
                if self.mode == WrapMode::Auto
                    && self.column > self.indentation.width()
                    && self.column.saturating_add(1).saturating_add(width) > self.columns
                {
                    self.newline();
                } else {
                    self.output.push(' ');
                    self.column += 1;
                }
            }
            PendingBreak::Soft => match self.mode {
                WrapMode::Auto => {
                    self.ensure_indent();
                    if self.column > self.indentation.width()
                        && self.column.saturating_add(1).saturating_add(width) > self.columns
                    {
                        self.newline();
                    } else {
                        self.output.push(' ');
                        self.column += 1;
                    }
                }
                WrapMode::None => {
                    self.ensure_indent();
                    self.output.push(' ');
                    self.column += 1;
                }
                WrapMode::Preserve => self.newline(),
            },
        }
        self.pending = PendingBreak::None;
        self.ensure_indent();
        self.output.push_str(word);
        self.column = self.column.saturating_add(width);
        self.line_start = false;
    }

    fn newline(&mut self) {
        self.pending = PendingBreak::None;
        self.output.push('\n');
        self.column = 0;
        self.line_start = true;
    }

    fn ensure_indent(&mut self) {
        if self.line_start {
            self.indentation.write_to(&mut self.output);
            self.column = self.indentation.width();
            self.line_start = false;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Indentation {
    step: usize,
    depth: usize,
}

impl Indentation {
    pub fn with_step(step: usize) -> Self {
        Self { step, depth: 0 }
    }

    pub fn push(&mut self) {
        self.depth = self.depth.saturating_add(1);
    }

    pub fn pop(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    pub fn width(&self) -> usize {
        self.step.saturating_mul(self.depth)
    }

    pub fn write_to(&self, output: &mut String) {
        output.extend(std::iter::repeat_n(' ', self.width()));
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OrderedListCounter {
    next: i64,
    style: ListNumberStyle,
    delimiter: ListNumberDelimiter,
}

impl OrderedListCounter {
    pub fn new(attributes: ListAttributes) -> Self {
        Self {
            // Letters have nothing before A, so an earlier start counts as A.
            next: match attributes.style {
                ListNumberStyle::LowerAlpha | ListNumberStyle::UpperAlpha => {
                    attributes.start.max(1)
                }
                _ => attributes.start,
            },
            style: attributes.style,
            delimiter: attributes.delimiter,
        }
    }

    pub fn next_marker(&mut self) -> String {
        let label = match self.style {
            ListNumberStyle::Example => "#".to_owned(),
            ListNumberStyle::LowerRoman => roman(self.next).to_ascii_lowercase(),
            ListNumberStyle::UpperRoman => roman(self.next),
            ListNumberStyle::LowerAlpha => alpha(self.next).to_ascii_lowercase(),
            ListNumberStyle::UpperAlpha => alpha(self.next),
            ListNumberStyle::DefaultStyle | ListNumberStyle::Decimal => self.next.to_string(),
        };
        self.next = self.next.saturating_add(1);
        match self.delimiter {
            ListNumberDelimiter::DefaultDelim | ListNumberDelimiter::Period => format!("{label}."),
            ListNumberDelimiter::OneParen => format!("{label})"),
            ListNumberDelimiter::TwoParens => format!("({label})"),
        }
    }
}

/// Zero has no numeral, and numbers that Roman numerals cannot write are `?`.
pub(crate) fn roman(mut value: i64) -> String {
    if !(0..=3999).contains(&value) {
        return "?".to_owned();
    }
    let mut output = String::new();
    for (amount, symbol) in [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ] {
        while value >= amount {
            output.push_str(symbol);
            value -= amount;
        }
    }
    output
}

/// Letters start over after Z.
fn alpha(value: i64) -> String {
    char::from(b'A' + (value - 1).rem_euclid(26) as u8).to_string()
}

/// Collect note bodies in stable document traversal order. Nested notes are
/// visited after their containing note, matching their appearance in the tree.
pub fn collect_notes(document: &Document) -> Vec<&[Block]> {
    let mut notes = Vec::new();
    collect_blocks(&document.blocks, &mut notes);
    for value in document.metadata.values() {
        collect_meta_notes(value, &mut notes);
    }
    notes
}

fn collect_meta_notes<'a>(value: &'a MetaValue, notes: &mut Vec<&'a [Block]>) {
    match value {
        MetaValue::Map(values) => values
            .values()
            .for_each(|value| collect_meta_notes(value, notes)),
        MetaValue::List(values) => values
            .iter()
            .for_each(|value| collect_meta_notes(value, notes)),
        MetaValue::Inlines(inlines) => collect_inline_notes(inlines, notes),
        MetaValue::Blocks(blocks) => collect_blocks(blocks, notes),
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
}

fn collect_blocks<'a>(blocks: &'a [Block], notes: &mut Vec<&'a [Block]>) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                collect_inline_notes(inlines, notes);
            }
            Block::LineBlock(lines) => lines
                .iter()
                .for_each(|line| collect_inline_notes(line, notes)),
            Block::BlockQuote(inner) | Block::Div(_, inner) => collect_blocks(inner, notes),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                items.iter().for_each(|item| collect_blocks(item, notes));
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    collect_inline_notes(term, notes);
                    definitions
                        .iter()
                        .for_each(|blocks| collect_blocks(blocks, notes));
                }
            }
            Block::Table(table) => {
                collect_caption_notes(&table.caption, notes);
                for row in table
                    .head
                    .rows
                    .iter()
                    .chain(table.bodies.iter().flat_map(|body| {
                        body.intermediate_head.iter().chain(body.body_rows.iter())
                    }))
                    .chain(table.foot.rows.iter())
                {
                    row.cells
                        .iter()
                        .for_each(|cell| collect_blocks(&cell.blocks, notes));
                }
            }
            Block::Figure(_, caption, content) => {
                collect_caption_notes(caption, notes);
                collect_blocks(content, notes);
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
}

fn collect_caption_notes<'a>(
    caption: &'a folio_core::model::Caption,
    notes: &mut Vec<&'a [Block]>,
) {
    if let Some(short) = &caption.short {
        collect_inline_notes(short, notes);
    }
    collect_blocks(&caption.long, notes);
}

fn collect_inline_notes<'a>(inlines: &'a [Inline], notes: &mut Vec<&'a [Block]>) {
    for inline in inlines {
        match inline {
            Inline::Note(blocks) => {
                notes.push(blocks);
                collect_blocks(blocks, notes);
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => collect_inline_notes(children, notes),
            Inline::Cite(citations, children) => {
                collect_inline_notes(children, notes);
                for citation in citations {
                    collect_inline_notes(&citation.prefix, notes);
                    collect_inline_notes(&citation.suffix, notes);
                }
            }
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
}
