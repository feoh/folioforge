//! The document model as slides: which blocks share a slide, its layout, and
//! the paragraphs, pictures and tables on it.
use crate::{
    docx::writer::{
        code_lines,
        package::{author_names, metadata_inlines},
    },
    highlight::looks::Palette,
    passes::{annotate_section_numbers, effective_slide_level, section_number},
    registry::FormatOptions,
    tiki::identifiers::{IdentifierOptions, IdentifierRegistry},
    xml_doc::{blocks_to_inlines, quotation_marks, section_parts, sections, simple_table},
};
use folio_core::model::{
    Alignment, Attr, Block, Document, Inline, ListAttributes, MathType, MetaValue, Table, Target,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const QUOTE_SIZE: i64 = 20;
const NOTE_SIZE: i64 = 18;
/// Left margin of a quotation in points.
const QUOTE_MARGIN: i64 = 100;
/// Space above a heading inside a slide in points.
const HEADING_SPACE: i64 = 30;
const SUPERSCRIPT: i64 = 30_000;
const SUBSCRIPT: i64 = -25_000;

/// A slide before its number is known.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum SlideId {
    Metadata,
    Contents,
    Body(usize),
    Notes,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Link {
    External(String, String),
    Slide(SlideId),
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct RunFormat {
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) underline: bool,
    pub(super) strike: bool,
    pub(super) small_caps: bool,
    pub(super) code: bool,
    pub(super) baseline: Option<i64>,
    /// Font size in points.
    pub(super) size: Option<i64>,
    pub(super) color: Option<String>,
    pub(super) link: Option<Link>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Piece {
    Run(RunFormat, String),
    Break,
    Math(MathType, String),
    Raw(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Marker {
    Bullet,
    Number(ListAttributes),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ParagraphFormat {
    pub(super) level: usize,
    pub(super) marker: Option<Marker>,
    pub(super) alignment: Option<Alignment>,
    /// Left margin and indent in points. Lists leave both open.
    pub(super) margin: Option<i64>,
    pub(super) indent: Option<i64>,
    pub(super) space_before: Option<i64>,
    pub(super) incremental: bool,
}

impl Default for ParagraphFormat {
    fn default() -> Self {
        Self {
            level: 0,
            marker: None,
            alignment: None,
            margin: Some(0),
            indent: Some(0),
            space_before: None,
            incremental: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Paragraph {
    pub(super) format: ParagraphFormat,
    pub(super) pieces: Vec<Piece>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Picture {
    pub(super) source: String,
    pub(super) title: String,
    pub(super) description: Vec<Piece>,
    pub(super) link: Option<Link>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Grid {
    /// Shares of the width; empty if the columns are equally wide.
    pub(super) widths: Vec<f64>,
    pub(super) columns: usize,
    pub(super) head: Option<Vec<Vec<Paragraph>>>,
    pub(super) rows: Vec<Vec<Vec<Paragraph>>>,
    pub(super) caption: Vec<Piece>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Shape {
    Text(Vec<Paragraph>),
    Picture(Picture),
    Table(Grid),
    Raw(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Layout {
    Metadata {
        title: Vec<Piece>,
        subtitle: Vec<Piece>,
        authors: Vec<Vec<Piece>>,
        date: Vec<Piece>,
    },
    Section(Vec<Piece>),
    Content(Vec<Piece>, Vec<Shape>),
    TwoColumn(Vec<Piece>, [Vec<Shape>; 2]),
    /// Each column has text, then other content.
    Comparison(Vec<Piece>, [[Vec<Shape>; 2]; 2]),
    /// Text beside other content.
    Captioned(Vec<Piece>, [Vec<Shape>; 2]),
    Blank,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Slide {
    pub(super) id: SlideId,
    pub(super) layout: Layout,
    pub(super) notes: Vec<Paragraph>,
    pub(super) background: Option<String>,
}

fn is_notes(block: &Block) -> bool {
    matches!(block, Block::Div(attr, _) if attr.classes == ["notes"])
}

fn is_columns(block: &Block) -> bool {
    matches!(block, Block::Div(attr, _) if attr.classes.iter().any(|class| class == "columns"))
}

fn is_image(inline: &Inline) -> bool {
    match inline {
        Inline::Image(..) => true,
        Inline::Link(_, content, _) => matches!(content.first(), Some(Inline::Image(..))),
        _ => false,
    }
}

fn is_display(inline: &Inline) -> bool {
    match inline {
        Inline::Math(MathType::DisplayMath, _) => true,
        Inline::Span(_, content) => {
            matches!(content.as_slice(), [Inline::Math(MathType::DisplayMath, _)])
        }
        _ => false,
    }
}

/// Content with each displayed formula apart from the text around it.
fn display_parts(content: &[Inline]) -> Vec<&[Inline]> {
    if !content.iter().any(is_display) {
        return vec![content];
    }
    let is_space = |inline: &&Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    content
        .chunk_by(|left, right| is_display(left) == is_display(right))
        .filter_map(|part| {
            let start = part.iter().take_while(is_space).count();
            let end = part.len() - part[start..].iter().rev().take_while(is_space).count();
            (start < end).then(|| &part[start..end])
        })
        .collect()
}

/// Whether a paragraph is a picture. One with a displayed formula is split
/// into paragraphs before pictures are looked for.
fn leads_with_image(content: &[Inline]) -> bool {
    content.first().is_some_and(is_image) && !content.iter().any(is_display)
}

fn starts_with_image(block: &Block) -> bool {
    match block {
        Block::Plain(content) | Block::Para(content) => leads_with_image(content),
        Block::Figure(..) => true,
        _ => false,
    }
}

fn is_not_text(block: &Block) -> bool {
    matches!(block, Block::Table(_)) || starts_with_image(block)
}

fn is_blank_text(text: &str) -> bool {
    text.chars().all(char::is_whitespace)
}

fn is_blank_inline(inline: &Inline) -> bool {
    match inline {
        Inline::Str(text)
        | Inline::Code(_, text)
        | Inline::Math(_, text)
        | Inline::RawInline(_, text) => is_blank_text(text),
        Inline::Emph(content)
        | Inline::Underline(content)
        | Inline::Strong(content)
        | Inline::Strikeout(content)
        | Inline::Superscript(content)
        | Inline::Subscript(content)
        | Inline::SmallCaps(content)
        | Inline::Quoted(_, content)
        | Inline::Span(_, content) => content.iter().all(is_blank_inline),
        Inline::Cite(..) | Inline::Link(..) | Inline::Image(..) => false,
        Inline::Note(blocks) => blocks.iter().all(is_blank_block),
        Inline::Space | Inline::SoftBreak | Inline::LineBreak => true,
    }
}

fn is_blank_block(block: &Block) -> bool {
    match block {
        Block::Plain(content) | Block::Para(content) | Block::Header(_, _, content) => {
            content.iter().all(is_blank_inline)
        }
        Block::LineBlock(lines) => lines.iter().flatten().all(is_blank_inline),
        Block::CodeBlock(_, text) | Block::RawBlock(_, text) => is_blank_text(text),
        Block::BlockQuote(blocks) | Block::Div(_, blocks) | Block::Figure(_, _, blocks) => {
            blocks.iter().all(is_blank_block)
        }
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter().flatten().all(is_blank_block)
        }
        Block::DefinitionList(items) => items.iter().all(|(term, definitions)| {
            term.iter().all(is_blank_inline) && definitions.iter().flatten().all(is_blank_block)
        }),
        Block::HorizontalRule => true,
        Block::Table(_) => false,
    }
}

fn is_list(block: &Block) -> bool {
    matches!(
        block,
        Block::BulletList(_) | Block::OrderedList(..) | Block::DefinitionList(_)
    )
}

/// Move the speaker notes out of blocks, however deep they are.
fn take_notes(blocks: &mut Vec<Block>, notes: &mut Vec<Block>) {
    let mut kept = Vec::with_capacity(blocks.len());
    for mut block in std::mem::take(blocks) {
        if is_notes(&block) {
            notes.push(block);
            continue;
        }
        match &mut block {
            Block::Plain(content) | Block::Para(content) | Block::Header(_, _, content) => {
                take_inline_notes(content, notes);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    take_inline_notes(line, notes);
                }
            }
            Block::BlockQuote(blocks) | Block::Div(_, blocks) => take_notes(blocks, notes),
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    take_notes(item, notes);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    take_inline_notes(term, notes);
                    for definition in definitions {
                        take_notes(definition, notes);
                    }
                }
            }
            Block::Figure(_, caption, blocks) => {
                take_notes(&mut caption.long, notes);
                take_notes(blocks, notes);
            }
            Block::Table(table) => {
                take_notes(&mut table.caption.long, notes);
                let bodies = table
                    .bodies
                    .iter_mut()
                    .flat_map(|body| body.intermediate_head.iter_mut().chain(&mut body.body_rows));
                let rows = table.head.rows.iter_mut().chain(bodies);
                for row in rows.chain(&mut table.foot.rows) {
                    for cell in &mut row.cells {
                        take_notes(&mut cell.blocks, notes);
                    }
                }
            }
            Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
        }
        kept.push(block);
    }
    *blocks = kept;
}

fn take_inline_notes(content: &mut [Inline], notes: &mut Vec<Block>) {
    for inline in content {
        match inline {
            Inline::Note(blocks) => take_notes(blocks, notes),
            Inline::Emph(content)
            | Inline::Underline(content)
            | Inline::Strong(content)
            | Inline::Strikeout(content)
            | Inline::Superscript(content)
            | Inline::Subscript(content)
            | Inline::SmallCaps(content)
            | Inline::Quoted(_, content)
            | Inline::Cite(_, content)
            | Inline::Link(_, content, _)
            | Inline::Image(_, content, _)
            | Inline::Span(_, content) => take_inline_notes(content, notes),
            _ => {}
        }
    }
}

/// Join neighboring runs of one format.
fn joined(pieces: Vec<Piece>) -> Vec<Piece> {
    let mut output: Vec<Piece> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        if let (Some(Piece::Run(format, text)), Piece::Run(next, more)) =
            (output.last_mut(), &piece)
            && format == next
        {
            text.push_str(more);
            continue;
        }
        output.push(piece);
    }
    output
}

fn is_openxml(format: &str) -> bool {
    format == "openxml"
}

fn attribute<'a>(attr: &'a Attr, name: &str) -> Option<&'a str> {
    attr.key_values
        .iter()
        .find_map(|(key, value)| (key == name).then_some(value.as_str()))
}

struct Builder<'a> {
    options: &'a FormatOptions,
    slide_level: i64,
    slide: SlideId,
    run: RunFormat,
    paragraph: ParagraphFormat,
    incremental: bool,
    in_quoted_list: bool,
    in_speaker_notes: bool,
    in_notes_slide: bool,
    notes: Vec<Vec<Block>>,
    anchors: HashMap<String, SlideId>,
}

impl Builder<'_> {
    fn with_run<T>(
        &mut self,
        change: impl FnOnce(&mut RunFormat),
        content: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let outer = self.run.clone();
        change(&mut self.run);
        let result = content(self);
        self.run = outer;
        result
    }

    fn with_paragraph<T>(
        &mut self,
        format: ParagraphFormat,
        content: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let outer = std::mem::replace(&mut self.paragraph, format);
        let result = content(self);
        self.paragraph = outer;
        result
    }

    fn with_incremental<T>(
        &mut self,
        incremental: bool,
        content: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let outer = std::mem::replace(&mut self.incremental, incremental);
        let result = content(self);
        self.incremental = outer;
        result
    }

    fn pieces(&mut self, inlines: &[Inline]) -> Vec<Piece> {
        let mut output = Vec::new();
        self.push_inlines(inlines, &mut output);
        joined(output)
    }

    fn push_inlines(&mut self, inlines: &[Inline], output: &mut Vec<Piece>) {
        for inline in inlines {
            self.push_inline(inline, output);
        }
    }

    fn push_text(&self, text: &str, output: &mut Vec<Piece>) {
        match output.last_mut() {
            Some(Piece::Run(format, last)) if *format == self.run => last.push_str(text),
            _ => output.push(Piece::Run(self.run.clone(), text.to_owned())),
        }
    }

    fn push_inline(&mut self, inline: &Inline, output: &mut Vec<Piece>) {
        let mut formatted = |change: fn(&mut RunFormat), content: &[Inline]| {
            self.with_run(change, |builder| builder.push_inlines(content, output));
        };
        match inline {
            Inline::Emph(content) => formatted(|run| run.italic = true, content),
            Inline::Strong(content) => formatted(|run| run.bold = true, content),
            Inline::Underline(content) => formatted(|run| run.underline = true, content),
            Inline::Strikeout(content) => formatted(|run| run.strike = true, content),
            Inline::SmallCaps(content) => formatted(|run| run.small_caps = true, content),
            Inline::Superscript(content) => {
                formatted(|run| run.baseline = Some(SUPERSCRIPT), content);
            }
            Inline::Subscript(content) => formatted(|run| run.baseline = Some(SUBSCRIPT), content),
            Inline::Str(text) => self.push_text(text, output),
            Inline::Space | Inline::SoftBreak => self.push_text(" ", output),
            Inline::LineBreak => output.push(Piece::Break),
            Inline::Code(_, text) => {
                self.with_run(
                    |run| run.code = true,
                    |builder| builder.push_text(text, output),
                );
            }
            Inline::Math(kind, text) => output.push(Piece::Math(*kind, text.clone())),
            Inline::RawInline(format, text) => {
                if is_openxml(format) {
                    output.push(Piece::Raw(text.clone()));
                }
            }
            Inline::Quoted(kind, content) => {
                let (open, close) = quotation_marks(*kind);
                self.push_text(&open.to_string(), output);
                self.push_inlines(content, output);
                self.push_text(&close.to_string(), output);
            }
            Inline::Link(_, content, target) => {
                let link = Link::External(target.url.clone(), target.title.clone());
                self.with_run(
                    |run| run.link = Some(link),
                    |builder| builder.push_inlines(content, output),
                );
            }
            Inline::Span(_, content) | Inline::Cite(_, content) | Inline::Image(_, content, _) => {
                self.push_inlines(content, output);
            }
            Inline::Note(blocks) => {
                if self.in_speaker_notes {
                    return;
                }
                self.notes.push(blocks.clone());
                let number = self.notes.len().to_string();
                self.with_run(
                    |run| {
                        run.baseline = Some(SUPERSCRIPT);
                        run.link = Some(Link::Slide(SlideId::Notes));
                    },
                    |builder| builder.push_text(&number, output),
                );
            }
        }
    }

    fn paragraphs(&mut self, blocks: &[Block]) -> Vec<Paragraph> {
        blocks
            .iter()
            .flat_map(|block| self.block_paragraphs(block))
            .collect()
    }

    fn text_paragraph(&mut self, content: &[Inline]) -> Paragraph {
        Paragraph {
            format: self.paragraph.clone(),
            pieces: self.pieces(content),
        }
    }

    fn block_paragraphs(&mut self, block: &Block) -> Vec<Paragraph> {
        match block {
            Block::Plain(content) | Block::Para(content) => self.math_paragraphs(content),
            Block::LineBlock(lines) => {
                let content = lines.join(&Inline::LineBreak);
                vec![self.text_paragraph(&content)]
            }
            Block::CodeBlock(attr, text) => vec![self.code_paragraph(attr, text)],
            Block::BlockQuote(blocks) => self.quotation(blocks),
            Block::Header(_, attr, content) => {
                self.register_anchor(&attr.identifier);
                let pieces =
                    self.with_run(|run| run.bold = true, |builder| builder.pieces(content));
                vec![Paragraph {
                    format: ParagraphFormat {
                        space_before: Some(HEADING_SPACE),
                        ..ParagraphFormat::default()
                    },
                    pieces,
                }]
            }
            Block::BulletList(items) => self.list(items, Marker::Bullet),
            Block::OrderedList(attributes, items) => self.list(items, Marker::Number(*attributes)),
            Block::DefinitionList(items) => {
                let format = ParagraphFormat {
                    incremental: self.lists_are_incremental(),
                    ..self.paragraph.clone()
                };
                self.with_paragraph(format, |builder| builder.definitions(items))
            }
            Block::Div(attr, blocks) => {
                let has = |name: &str| attr.classes.iter().any(|class| class == name);
                let incremental = if has("incremental") {
                    true
                } else if has("nonincremental") {
                    false
                } else {
                    self.incremental
                };
                self.with_incremental(incremental, |builder| builder.paragraphs(blocks))
            }
            Block::Figure(_, caption, blocks) => {
                let mut output = self.paragraphs(blocks);
                output.extend(self.paragraphs(&caption.long));
                output
            }
            Block::RawBlock(..) | Block::HorizontalRule | Block::Table(_) => Vec::new(),
        }
    }

    /// A list at the start of a quotation is not quoted: its items appear one
    /// by one if those of other lists do not, and the other way around.
    fn quotation(&mut self, blocks: &[Block]) -> Vec<Paragraph> {
        if let Some((list, rest)) = blocks.split_first().filter(|(first, _)| is_list(first)) {
            let outer = std::mem::replace(&mut self.in_quoted_list, true);
            let mut output = self.block_paragraphs(list);
            self.in_quoted_list = outer;
            output.append(&mut self.quotation(rest));
            return output;
        }
        let format = ParagraphFormat {
            margin: Some(QUOTE_MARGIN),
            indent: Some(0),
            ..self.paragraph.clone()
        };
        self.with_paragraph(format, |builder| {
            builder.with_run(
                |run| run.size = Some(QUOTE_SIZE),
                |builder| builder.paragraphs(blocks),
            )
        })
    }

    fn definitions(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) -> Vec<Paragraph> {
        let mut output = Vec::new();
        for (term, definitions) in items {
            output.push(self.with_run(
                |run| run.bold = true,
                |builder| builder.text_paragraph(term),
            ));
            for definition in definitions {
                output.append(&mut self.quotation(definition));
            }
        }
        output
    }

    /// A displayed formula stands in a paragraph of its own.
    fn math_paragraphs(&mut self, content: &[Inline]) -> Vec<Paragraph> {
        display_parts(content)
            .into_iter()
            .map(|part| self.text_paragraph(part))
            .collect()
    }

    fn code_paragraph(&mut self, attr: &Attr, text: &str) -> Paragraph {
        let format = ParagraphFormat {
            marker: None,
            margin: None,
            indent: Some(0),
            incremental: false,
            ..self.paragraph.clone()
        };
        let mut run = self.run.clone();
        run.code = true;
        let mut pieces = Vec::new();
        match code_lines(self.options, attr, text) {
            Some(lines) => {
                let palette = Palette::of(&self.options.syntax_highlighting);
                let highlighted = |name: &str, text: String| {
                    let look = palette.look(name.trim_end_matches("Tok"));
                    let run = RunFormat {
                        code: true,
                        bold: look.bold,
                        italic: look.italic,
                        underline: look.underlined,
                        color: look
                            .color
                            .map(|color| color.trim_start_matches('#').to_owned()),
                        ..RunFormat::default()
                    };
                    Piece::Run(run, text)
                };
                for (index, line) in lines.into_iter().enumerate() {
                    if index > 0 {
                        pieces.push(Piece::Break);
                    }
                    pieces.extend(line.into_iter().map(|(name, text)| highlighted(name, text)));
                }
            }
            None => pieces.push(Piece::Run(run, text.to_owned())),
        }
        Paragraph {
            format,
            pieces: joined(pieces),
        }
    }

    fn lists_are_incremental(&self) -> bool {
        self.incremental != self.in_quoted_list
    }

    fn list(&mut self, items: &[Vec<Block>], marker: Marker) -> Vec<Paragraph> {
        let format = ParagraphFormat {
            marker: Some(marker),
            margin: None,
            indent: None,
            incremental: self.lists_are_incremental(),
            ..self.paragraph.clone()
        };
        let continuation = ParagraphFormat {
            level: format.level + 1,
            marker: None,
            ..format.clone()
        };
        let mut output = Vec::new();
        for item in items {
            let Some((first, rest)) = item.split_first() else {
                continue;
            };
            output.extend(
                self.with_paragraph(format.clone(), |builder| builder.block_paragraphs(first)),
            );
            output.extend(
                self.with_paragraph(continuation.clone(), |builder| builder.paragraphs(rest)),
            );
        }
        output
    }

    fn picture(&mut self, image: &Inline) -> Option<Shape> {
        let (image, link) = match image {
            Inline::Link(_, content, target) => (
                content.first()?,
                Some(Link::External(target.url.clone(), target.title.clone())),
            ),
            image => (image, None),
        };
        let Inline::Image(_, description, target) = image else {
            return None;
        };
        Some(Shape::Picture(Picture {
            source: target.url.clone(),
            title: target.title.clone(),
            description: self.pieces(description),
            link,
        }))
    }

    fn shape(&mut self, block: &Block) -> Result<Shape, String> {
        match block {
            Block::Plain(content) | Block::Para(content) if leads_with_image(content) => {
                if let Some(picture) = self.picture(&content[0]) {
                    return Ok(picture);
                }
            }
            Block::Figure(_, _, blocks) => {
                if let [block] = blocks.as_slice() {
                    return self.shape(block);
                }
            }
            Block::Table(table) => return Ok(Shape::Table(self.grid(table)?)),
            Block::RawBlock(format, text) if is_openxml(format) => {
                return Ok(Shape::Raw(text.clone()));
            }
            _ => {}
        }
        Ok(Shape::Text(self.block_paragraphs(block)))
    }

    fn cells(&mut self, table: &Table, row: &[&[Block]]) -> Vec<Vec<Paragraph>> {
        row.iter()
            .zip(&table.columns)
            .map(|(blocks, column)| {
                let format = ParagraphFormat {
                    alignment: Some(column.alignment),
                    ..ParagraphFormat::default()
                };
                self.with_paragraph(format, |builder| builder.paragraphs(blocks))
            })
            .collect()
    }

    fn grid(&mut self, table: &Table) -> Result<Grid, String> {
        let caption: Vec<Block> = table
            .caption
            .long
            .iter()
            .flat_map(|block| match block {
                Block::Plain(content) | Block::Para(content) => display_parts(content)
                    .into_iter()
                    .map(|part| Block::Plain(part.to_vec()))
                    .collect(),
                block => vec![block.clone()],
            })
            .collect();
        let caption = blocks_to_inlines(&caption);
        let caption = self.pieces(&caption);
        let simple = simple_table(table)?;
        let head = simple.header.map(|row| self.cells(table, &row));
        let rows = simple
            .rows
            .iter()
            .map(|row| self.cells(table, row))
            .collect();
        let widths: Option<Vec<f64>> = table.columns.iter().map(|column| column.width).collect();
        Ok(Grid {
            widths: widths
                .filter(|widths| widths.iter().all(|width| *width > 0.0))
                .unwrap_or_default(),
            columns: table.columns.len(),
            head,
            rows,
            caption,
        })
    }

    fn shapes(&mut self, blocks: &[Block]) -> Result<Vec<Shape>, String> {
        let mut output: Vec<Shape> = Vec::new();
        for block in blocks {
            match self.shape(block)? {
                Shape::Text(paragraphs) if paragraphs.is_empty() => {}
                Shape::Text(mut paragraphs) => {
                    if let Some(Shape::Text(previous)) = output.last_mut() {
                        previous.append(&mut paragraphs);
                    } else {
                        output.push(Shape::Text(paragraphs));
                    }
                }
                shape => output.push(shape),
            }
        }
        Ok(output)
    }

    fn register_anchor(&mut self, identifier: &str) {
        if !identifier.is_empty() {
            self.anchors.insert(identifier.to_owned(), self.slide);
        }
    }

    /// Group blocks by slide. Pictures, tables and columns follow a lone
    /// heading or start a slide of their own.
    fn split(&self, blocks: Vec<Block>) -> Vec<Vec<Block>> {
        let mut slides = Vec::new();
        let mut current: Vec<Block> = Vec::new();
        let mut finish = |current: &mut Vec<Block>| {
            if !current.is_empty() {
                slides.push(std::mem::take(current));
            }
        };
        let is_heading_only = |current: &[Block]| {
            matches!(current, [Block::Header(level, ..), rest @ ..]
                if (*level == self.slide_level || self.slide_level == 0)
                    && rest.iter().all(is_notes))
        };
        let mut blocks = blocks.into_iter();
        let take_leading_notes = |blocks: &mut std::vec::IntoIter<Block>| {
            let count = blocks.as_slice().iter().take_while(|block| is_notes(block));
            let count = count.count();
            blocks.by_ref().take(count).collect::<Vec<_>>()
        };
        while let Some(block) = blocks.next() {
            match block {
                Block::HorizontalRule => finish(&mut current),
                Block::Header(level, ..) if level <= self.slide_level => {
                    finish(&mut current);
                    current.push(block);
                    current.append(&mut take_leading_notes(&mut blocks));
                    if level < self.slide_level {
                        finish(&mut current);
                    }
                }
                Block::Plain(mut content) | Block::Para(mut content)
                    if leads_with_image(&content) =>
                {
                    if !is_heading_only(&current) && current.iter().any(is_not_text) {
                        finish(&mut current);
                    }
                    let rest = content.split_off(1);
                    current.push(Block::Para(content));
                    // Notes belong to what stands right before them.
                    if rest.is_empty() {
                        current.append(&mut take_leading_notes(&mut blocks));
                    }
                    finish(&mut current);
                    if !rest.is_empty() {
                        current.push(Block::Para(rest));
                    }
                }
                Block::Table(_) => {
                    if current.iter().any(is_not_text) {
                        finish(&mut current);
                    }
                    current.push(block);
                    current.append(&mut take_leading_notes(&mut blocks));
                }
                block if is_columns(&block) => {
                    if !is_heading_only(&current) {
                        finish(&mut current);
                    }
                    current.push(block);
                    current.append(&mut take_leading_notes(&mut blocks));
                    finish(&mut current);
                }
                block => current.push(block),
            }
        }
        finish(&mut current);
        slides
    }

    fn speaker_notes(&mut self, blocks: &[Block]) -> Vec<Paragraph> {
        let outer = std::mem::replace(&mut self.in_speaker_notes, true);
        let mut output: Vec<Paragraph> = Vec::new();
        for paragraph in self.paragraphs(blocks) {
            if !output.is_empty() {
                output.push(Paragraph::default());
            }
            output.push(paragraph);
        }
        self.in_speaker_notes = outer;
        for paragraph in &mut output {
            for piece in &mut paragraph.pieces {
                if let Piece::Run(format, _) = piece {
                    format.link = None;
                }
            }
            paragraph.pieces = joined(std::mem::take(&mut paragraph.pieces));
        }
        output
    }

    fn slide(&mut self, id: SlideId, mut blocks: Vec<Block>) -> Result<Slide, String> {
        self.slide = id;
        // Notes inside other blocks come before the slide's own.
        let (own, rest): (Vec<Block>, Vec<Block>) = blocks.into_iter().partition(is_notes);
        blocks = rest;
        let mut notes = Vec::new();
        take_notes(&mut blocks, &mut notes);
        notes.extend(own);
        let notes = self.speaker_notes(&notes);
        let mut background = None;
        let layout = match blocks.split_first() {
            Some((Block::Header(level, attr, title), rest))
                if *level <= self.slide_level || self.slide_level == 0 =>
            {
                self.register_anchor(&attr.identifier);
                background = ["background-image", "data-background-image"]
                    .iter()
                    .find_map(|name| attribute(attr, name))
                    .map(str::to_owned);
                let heading = self.pieces(title);
                if *level < self.slide_level {
                    Layout::Section(heading)
                } else {
                    match self.body(rest)? {
                        Layout::Content(_, shapes) => Layout::Content(heading, shapes),
                        Layout::TwoColumn(_, columns) => Layout::TwoColumn(heading, columns),
                        Layout::Comparison(_, columns) => Layout::Comparison(heading, columns),
                        Layout::Captioned(_, parts) => Layout::Captioned(heading, parts),
                        Layout::Blank if title.iter().all(is_blank_inline) => Layout::Blank,
                        Layout::Blank => Layout::Content(heading, Vec::new()),
                        other => other,
                    }
                }
            }
            _ => self.body(&blocks)?,
        };
        Ok(Slide {
            id,
            layout,
            notes,
            background,
        })
    }

    fn body(&mut self, blocks: &[Block]) -> Result<Layout, String> {
        let is_column = |attr: &Attr| attr.classes.iter().any(|class| class == "column");
        if let Some(block @ Block::Div(_, columns)) = blocks.first()
            && is_columns(block)
            && let Some(Block::Div(left, left_blocks)) = columns.first()
            && is_column(left)
        {
            // A column has room for what would fit on one slide.
            let first = |blocks: &Vec<Block>| self.split(blocks.clone()).into_iter().next();
            let right_blocks = match columns.get(1) {
                Some(Block::Div(right, right_blocks)) if is_column(right) => right_blocks,
                _ => {
                    let blocks = first(left_blocks).unwrap_or_default();
                    return Ok(Layout::Content(Vec::new(), self.shapes(&blocks)?));
                }
            };
            let split =
                |blocks: &[Block]| blocks.iter().position(is_not_text).unwrap_or(blocks.len());
            let compares = [left_blocks, right_blocks].iter().any(|blocks| {
                let text = split(blocks);
                text > 0 && text < blocks.len()
            });
            if !compares {
                // That is, if both columns have content.
                let (left_blocks, right_blocks) = first(left_blocks)
                    .zip(first(right_blocks))
                    .unwrap_or_else(|| (left_blocks.clone(), right_blocks.clone()));
                let left = self.shapes(&left_blocks)?;
                let right = self.shapes(&right_blocks)?;
                return Ok(Layout::TwoColumn(Vec::new(), [left, right]));
            }
            let mut column = |blocks: &[Block]| {
                let (text, content) = blocks.split_at(split(blocks));
                Ok::<_, String>([self.shapes(text)?, self.shapes(content)?])
            };
            let columns = [column(left_blocks)?, column(right_blocks)?];
            return Ok(Layout::Comparison(Vec::new(), columns));
        }
        if blocks.iter().all(is_blank_block) {
            return Ok(Layout::Blank);
        }
        if self.in_notes_slide {
            self.run.size = Some(NOTE_SIZE);
        }
        let text = blocks.iter().position(is_not_text).unwrap_or(blocks.len());
        if text > 0 && !self.in_notes_slide && blocks.get(text).is_some_and(starts_with_image) {
            let (text, content) = blocks.split_at(text);
            let parts = [self.shapes(text)?, self.shapes(content)?];
            return Ok(Layout::Captioned(Vec::new(), parts));
        }
        Ok(Layout::Content(Vec::new(), self.shapes(blocks)?))
    }

    fn metadata_slide(&mut self, metadata: &BTreeMap<String, MetaValue>) -> Option<Slide> {
        self.slide = SlideId::Metadata;
        let mut field = |name: &str| {
            let content = metadata.get(name).map(metadata_inlines).unwrap_or_default();
            self.pieces(&content)
        };
        let (title, subtitle, date) = (field("title"), field("subtitle"), field("date"));
        let authors: Vec<_> = metadata
            .get("author")
            .map(author_names)
            .unwrap_or_default()
            .iter()
            .map(|author| self.pieces(author))
            .collect();
        let empty =
            title.is_empty() && subtitle.is_empty() && authors.is_empty() && date.is_empty();
        (!empty).then_some(Slide {
            id: SlideId::Metadata,
            layout: Layout::Metadata {
                title,
                subtitle,
                authors,
                date,
            },
            notes: Vec::new(),
            background: None,
        })
    }

    /// Point links with a fragment to the slide that has its anchor.
    fn resolve_link(&self, link: &mut Option<Link>) {
        if let Some(Link::External(url, _)) = link
            && let Some(anchor) = url.strip_prefix('#')
        {
            *link = self.anchors.get(anchor).copied().map(Link::Slide);
        }
    }

    fn resolve_pieces(&self, pieces: &mut Vec<Piece>) {
        for piece in pieces.iter_mut() {
            if let Piece::Run(format, _) = piece {
                self.resolve_link(&mut format.link);
            }
        }
        *pieces = joined(std::mem::take(pieces));
    }

    fn resolve_shape(&self, shape: &mut Shape) {
        let resolve = |paragraphs: &mut Vec<Paragraph>| {
            for paragraph in paragraphs {
                self.resolve_pieces(&mut paragraph.pieces);
            }
        };
        match shape {
            Shape::Text(paragraphs) => resolve(paragraphs),
            Shape::Picture(picture) => {
                self.resolve_link(&mut picture.link);
                self.resolve_pieces(&mut picture.description);
            }
            Shape::Table(grid) => {
                self.resolve_pieces(&mut grid.caption);
                // As in Pandoc, links in cells are not looked at.
            }
            Shape::Raw(_) => {}
        }
    }

    fn resolve_slide(&self, slide: &mut Slide) {
        let (heading, shapes): (_, Vec<&mut Shape>) = match &mut slide.layout {
            Layout::Metadata {
                title,
                subtitle,
                authors,
                date,
            } => {
                for pieces in [title, subtitle, date].into_iter().chain(authors) {
                    self.resolve_pieces(pieces);
                }
                return;
            }
            Layout::Section(heading) => (heading, Vec::new()),
            Layout::Content(heading, shapes) => (heading, shapes.iter_mut().collect()),
            Layout::TwoColumn(heading, parts) | Layout::Captioned(heading, parts) => {
                (heading, parts.iter_mut().flatten().collect())
            }
            Layout::Comparison(heading, columns) => {
                (heading, columns.iter_mut().flatten().flatten().collect())
            }
            Layout::Blank => return,
        };
        self.resolve_pieces(heading);
        for shape in shapes {
            self.resolve_shape(shape);
        }
    }
}

fn is_blank_pieces(pieces: &[Piece]) -> bool {
    pieces.iter().all(|piece| match piece {
        Piece::Run(_, text) => is_blank_text(text),
        Piece::Math(_, text) => is_blank_text(text),
        Piece::Raw(text) => is_blank_text(text),
        Piece::Break => false,
    })
}

fn is_blank_shape(shape: &Shape) -> bool {
    matches!(shape, Shape::Text(paragraphs)
        if paragraphs.iter().all(|paragraph| is_blank_pieces(&paragraph.pieces)))
}

/// Whether nothing would show on a slide.
fn is_empty_slide(slide: &Slide) -> bool {
    if !slide.notes.is_empty() || slide.background.is_some() {
        return false;
    }
    let (heading, mut shapes): (_, Box<dyn Iterator<Item = &Shape>>) = match &slide.layout {
        Layout::Metadata {
            title,
            subtitle,
            authors,
            date,
        } => {
            return [title, subtitle, date]
                .into_iter()
                .chain(authors)
                .all(|pieces| is_blank_pieces(pieces));
        }
        Layout::Section(heading) => (heading, Box::new(std::iter::empty())),
        Layout::Content(heading, shapes) => (heading, Box::new(shapes.iter())),
        Layout::TwoColumn(heading, parts) | Layout::Captioned(heading, parts) => {
            (heading, Box::new(parts.iter().flatten()))
        }
        Layout::Comparison(heading, columns) => {
            (heading, Box::new(columns.iter().flatten().flatten()))
        }
        Layout::Blank => return false,
    };
    is_blank_pieces(heading) && shapes.all(is_blank_shape)
}

fn anchors(blocks: &[Block]) -> BTreeSet<&str> {
    let mut found = BTreeSet::new();
    crate::xml_doc::visit_blocks(blocks, &mut |block| {
        if let Block::Header(_, attr, _) = block {
            found.insert(attr.identifier.as_str());
        }
    });
    found
}

/// Items of the table of contents: the sections, without those that are not
/// to be listed.
fn contents_entries(blocks: &[Block], depth: usize, numbered: bool) -> Vec<Vec<Block>> {
    let mut items = Vec::new();
    for block in blocks {
        let Some((section, level, attr, title, content)) = section_parts(block) else {
            // A container of just one other container is looked into.
            if let Block::Div(_, inner) = block
                && let [Block::Div(..)] = inner.as_slice()
            {
                items.append(&mut contents_entries(inner, depth, numbered));
            }
            continue;
        };
        let given = attr.key_values.iter().find(|(name, _)| name == "number");
        let given = given.map(|(_, number)| number.as_str());
        let number = given.or_else(|| section_number(attr).filter(|_| numbered));
        // As in Pandoc, a heading with a number is listed in any case.
        if usize::try_from(level).is_ok_and(|level| level > depth)
            || number.is_none() && attr.classes.iter().any(|class| class == "unlisted")
        {
            continue;
        }
        let mut title = crate::html::without_links_and_notes(title);
        if let Some(number) = number.filter(|_| numbered) {
            title.splice(0..0, [Inline::Str(number.to_owned()), Inline::Space]);
        }
        let title = if section.identifier.is_empty() {
            title
        } else {
            vec![Inline::Link(
                Attr::empty(),
                title,
                Target {
                    url: format!("#{}", section.identifier),
                    title: String::new(),
                },
            )]
        };
        let mut item = vec![Block::Plain(title)];
        let children = contents_entries(content, depth, numbered);
        if !children.is_empty() {
            item.push(Block::BulletList(children));
        }
        items.push(item);
    }
    items
}

/// A numbered note as it stands on the slide of notes.
fn note_blocks(number: usize, blocks: &[Block]) -> Vec<Block> {
    let label = Inline::Str(format!("{number}."));
    match blocks.split_first() {
        Some((Block::Para(content), rest)) => {
            let mut first = vec![label, Inline::Space];
            first.extend_from_slice(content);
            std::iter::once(Block::Para(first))
                .chain(rest.iter().cloned())
                .collect()
        }
        _ => std::iter::once(Block::Para(vec![label]))
            .chain(blocks.iter().cloned())
            .collect(),
    }
}

/// The slides of a document, whose blocks move into them.
pub(super) fn build(
    document: &mut Document,
    options: &FormatOptions,
) -> Result<Vec<Slide>, String> {
    let slide_level = effective_slide_level(document, options.slide_level);
    let mut registry = IdentifierRegistry::default();
    for anchor in anchors(&document.blocks) {
        registry.reserve(anchor);
    }
    let mut blocks = std::mem::take(&mut document.blocks);
    let metadata = &document.metadata;
    let mut builder = Builder {
        slide_level,
        options,
        slide: SlideId::Metadata,
        run: RunFormat::default(),
        paragraph: ParagraphFormat::default(),
        incremental: options.incremental.unwrap_or(false),
        in_quoted_list: false,
        in_speaker_notes: false,
        in_notes_slide: false,
        notes: Vec::new(),
        anchors: HashMap::new(),
    };
    let heading = |key: &str, default: &str| match metadata.get(key) {
        Some(value) => metadata_inlines(value),
        None => crate::xml_tree::words(default),
    };

    let mut slides: Vec<Slide> = Vec::new();
    if let Some(mut slide) = builder.metadata_slide(metadata) {
        let notes = blocks.iter().take_while(|block| is_notes(block)).count();
        let mut spoken = match metadata.get("notes") {
            Some(MetaValue::Blocks(blocks)) => blocks.clone(),
            Some(value @ (MetaValue::Inlines(_) | MetaValue::String(_))) => {
                vec![Block::Plain(metadata_inlines(value))]
            }
            _ => Vec::new(),
        };
        spoken.extend(blocks.drain(..notes));
        slide.notes = builder.speaker_notes(&spoken);
        slides.push(slide);
    }
    let front = slides.len();
    let listed = options.table_of_contents.then(|| blocks.clone());
    let groups = builder.split(blocks);
    for (index, group) in groups.into_iter().enumerate() {
        slides.push(builder.slide(SlideId::Body(index), group)?);
    }

    let mut endnotes = Vec::new();
    if !builder.notes.is_empty() {
        let title = heading("notes-title", "Notes");
        let mut attr = Attr::empty();
        attr.identifier = registry.register(
            IdentifierOptions {
                auto: true,
                gfm: false,
                ascii: false,
            },
            &title,
        );
        endnotes.push(Block::Header(builder.slide_level, attr, title));
        for (index, note) in builder.notes.iter().enumerate() {
            endnotes.extend(note_blocks(index + 1, note));
        }
    }
    if let Some(listed) = listed {
        let mut content = Document::empty();
        content.blocks = listed;
        content.blocks.extend_from_slice(&endnotes);
        if options.number_sections {
            content = annotate_section_numbers(&content, &[]);
        }
        let entries = contents_entries(
            &sections(&content.blocks)?,
            options.toc_depth,
            options.number_sections,
        );
        let blocks = vec![
            Block::Header(
                builder.slide_level,
                Attr::empty(),
                heading("toc-title", "Table of Contents"),
            ),
            Block::BulletList(entries),
        ];
        let slide = builder.slide(SlideId::Contents, blocks)?;
        slides.insert(front, slide);
    }
    if !endnotes.is_empty() {
        builder.in_notes_slide = true;
        slides.push(builder.slide(SlideId::Notes, endnotes)?);
    }
    slides.retain(|slide| !is_empty_slide(slide));
    for slide in &mut slides {
        builder.resolve_slide(slide);
    }
    Ok(slides)
}
