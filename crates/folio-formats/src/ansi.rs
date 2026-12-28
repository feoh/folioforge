//! Styled text for terminals.
//!
//! Styles nest in the document but not on a terminal, and must not leak
//! across line ends. The layout therefore carries markers, which [`apply`]
//! turns into complete style settings wherever the visible style changes.

use crate::creole::uri::is_haskell_space;
use crate::highlight::looks::{Palette, terminal_settings};
use crate::highlight::{Token, TokenKind};
use crate::layout::blocks::wrap_columns;
use crate::layout::width as text_width;
use crate::plain::{quotation_marks, shifted, subscript, superscript};
use crate::registry::{FormatError, FormatOptions, SyntaxHighlighting};
use crate::template;
use crate::tex_layout::{Doc, join, stack};
use crate::writer::{OrderedListCounter, WrapMode, sanitize_terminal_text};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, DiagnosticCode, Document, Inline, ListAttributes,
    ListNumberStyle, MathType, MetaValue, Row, Table,
};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;

const RESET: &str = "\x1b[0m";
const LINK_END: &str = "\x1b]8;;\x1b\\";

// Markers are control characters, which document text cannot contain.
const PUSH: char = '\u{1}';
const POP: char = '\u{2}';
const RAW_START: char = '\u{3}';
const RAW_END: char = '\u{4}';
const PREFIX_START: &str = "\u{5}";
const PREFIX_END: &str = "\u{6}";
/// An empty prefix: nothing to see, but the blank line before it stays.
const EMPTY_ITEM: &str = "\u{5}\u{6}";
/// Style numbers follow [`PUSH`] as private-use characters.
const STYLE_BASE: u32 = 0xf_0000;

fn leading_space_before_wide_word(blocks: &[Block], columns: usize) -> bool {
    let inlines = blocks.iter().find_map(|block| match block {
        Block::Plain(inlines) | Block::Para(inlines) if !inlines.is_empty() => {
            Some(Some(inlines.as_slice()))
        }
        Block::Plain(..) | Block::Para(..) => None,
        Block::CodeBlock(_, text) if text.is_empty() => None,
        Block::RawBlock(format, text) if format != "ansi" || text.is_empty() => None,
        Block::BlockQuote(children) | Block::Div(_, children) if children.is_empty() => None,
        Block::LineBlock(lines) if lines.is_empty() => None,
        _ => Some(None),
    });
    let Some(Some(inlines)) = inlines else {
        return false;
    };
    let leading_spaces = inlines
        .iter()
        .take_while(|inline| matches!(inline, Inline::Space | Inline::SoftBreak))
        .count();
    if leading_spaces == 0 {
        return false;
    }
    let text = crate::layout::blocks::stringify(inlines);
    let first_word_start = text
        .find(|character: char| !character.is_whitespace())
        .unwrap_or(text.len());
    let leading_text = &text[..first_word_start];
    if !leading_text.chars().all(|character| character == ' ') {
        return false;
    }
    let first_word = text[first_word_start..]
        .split_whitespace()
        .next()
        .unwrap_or_default();
    crate::layout::width(first_word) + crate::layout::width(leading_text) > columns
}

pub(crate) fn render(
    document: &Document,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<String, FormatError> {
    let numbered;
    let document = if options.number_sections {
        numbered = crate::passes::annotate_section_numbers(document, &[]);
        &numbered
    } else {
        document
    };
    let mut renderer = Renderer {
        options,
        math_errors: Vec::new(),
        columns: options.columns,
        changes: Vec::new(),
        notes: Vec::new(),
        active_note: None,
        in_link: false,
        in_definition: false,
        capitals: false,
        in_figure: false,
        in_cell: false,
        error: None,
    };
    let mut variables = template::begin(document, options, &mut renderer)?;
    if let Some(variables) = &mut variables {
        let json = variables.text("meta-json").unwrap_or_default();
        variables.insert("meta-json", without_markers(&json.render(None)));
        // The notes of the title are numbered again, but written once.
        let notes = std::mem::take(&mut renderer.notes);
        let math_errors = std::mem::take(&mut renderer.math_errors);
        let title_block = renderer.title_block(document);
        renderer.notes = notes;
        renderer.math_errors = math_errors;
        variables.define("titleblock", title_block);
    }
    let mut body = renderer.blocks(&document.blocks);
    if options.wrap == WrapMode::Auto
        && leading_space_before_wide_word(&document.blocks, options.columns)
    {
        body = Doc::text("\n").then(body);
    }
    let note_section = renderer.note_section();
    if !note_section.is_empty() {
        body = body.above_blank(note_section);
    }
    for (source, error) in renderer.math_errors {
        context.warn(
            DiagnosticCode::MathConversionFallback,
            format!("Could not convert TeX math {source}, rendering as TeX"),
            Some(error),
        );
    }
    if let Some(error) = renderer.error {
        return Err(error);
    }
    let ends_line = body.ends_line() || body.ends_in_space_line();
    // The line end of code is part of its text.
    let ends_in_text = body.ends_in_newline();
    let mut marked = body.render_with(wrap_columns(options), PREFIX_START, PREFIX_END);
    let text_end = marked.trim_end_matches('\n').len();
    marked.truncate(text_end);
    if let Some(variables) = variables {
        // Styles without any text at the end do not start a line.
        let last_line = marked.rfind('\n').map_or(0, |end| end + 1);
        if !ends_in_text && last_line < marked.len() && is_only_styles(&marked[last_line..]) {
            marked.truncate(last_line);
            if last_line > 0 {
                // The template merges one line end with its own.
                marked.push('\n');
            }
        }
        marked = template::fill("ansi", options, variables, crate::layout::text(&marked))?;
        let output = apply(&marked, &renderer.changes);
        return Ok(format!("{output}{RESET}{LINK_END}"));
    }
    // Line ends without any text before them are not written.
    let last_line = marked.rsplit('\n').next().unwrap_or_default();
    let is_ended = !ends_in_text && is_only_styles(last_line);
    if ends_line && !marked.is_empty() && !is_ended {
        marked.push('\n');
    }
    let mut output = apply(&marked, &renderer.changes);
    // A link at the end has reset everything already.
    if !output.ends_with(&format!("{RESET}{LINK_END}")) {
        // Highlighted code ends with a reset of its own.
        if marked.ends_with(RAW_END) || !output.ends_with(RESET) {
            output.push_str(RESET);
        }
        output.push_str(LINK_END);
    }
    output.push('\n');
    Ok(output)
}

/// JSON with the escaped markers of styles taken out.
fn without_markers(json: &str) -> String {
    let mut output = String::with_capacity(json.len());
    let mut rest = json;
    while let Some(start) = rest.find("\\u000") {
        output.push_str(&rest[..start]);
        let marker = rest[start..].chars().nth(5);
        rest = &rest[(start + 6).min(rest.len())..];
        match marker {
            Some('1') => {
                let mut characters = rest.chars();
                characters.next();
                rest = characters.as_str();
            }
            Some('3') => rest = rest.split_once("\\u0004").map_or("", |(_, rest)| rest),
            _ => {}
        }
    }
    output + rest
}

/// Metadata laid out with its style markers still in place.
impl template::FragmentWriter for Renderer<'_> {
    fn keeps_last_space(&self) -> bool {
        true
    }
    fn inlines(&mut self, inlines: &[Inline]) -> Result<crate::layout::Doc, FormatError> {
        Ok(Renderer::inlines(self, inlines).into())
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<crate::layout::Doc, FormatError> {
        let body = Renderer::blocks(self, blocks);
        let marked = body.render_with(wrap_columns(self.options), PREFIX_START, PREFIX_END);
        Ok(crate::layout::text(&marked))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Style {
    bold: bool,
    italic: bool,
    color: Option<u8>,
    background: Option<u8>,
    underline: bool,
    strike: bool,
    link: Option<String>,
}

impl Style {
    fn has_default_look(&self) -> bool {
        Self {
            link: None,
            ..self.clone()
        } == Self::default()
    }

    /// The full setting, because a terminal keeps what is not mentioned.
    fn settings(&self) -> String {
        if self.has_default_look() {
            return RESET.into();
        }
        let choose = |is_on: bool, on: u8, off: u8| if is_on { on } else { off };
        [
            choose(self.bold, 1, 22),
            choose(self.italic, 3, 23),
            self.color.unwrap_or(39),
            self.background.unwrap_or(49),
            choose(self.underline, 4, 24),
            choose(self.strike, 9, 29),
        ]
        .iter()
        .map(|code| format!("\x1b[{code}m"))
        .collect()
    }
}

#[derive(Clone, Debug)]
enum Change {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    CodeBlock,
    Link(String),
}

impl Change {
    fn apply(&self, style: &mut Style) {
        match self {
            Self::Bold => style.bold = true,
            Self::Italic => style.italic = true,
            Self::Underline => style.underline = true,
            Self::Strike => style.strike = true,
            Self::Code => {
                style.color = Some(31);
                style.background = Some(47);
            }
            Self::CodeBlock => style.color = Some(31),
            Self::Link(target) => {
                style.color = Some(36);
                style.underline = true;
                style.link = Some(target.clone());
            }
        }
    }
}

/// Replace markers by terminal sequences.
fn apply(marked: &str, changes: &[Change]) -> String {
    let mut out = String::with_capacity(marked.len());
    let mut stack = vec![Style::default()];
    let mut current = Style::default();
    // Prefixes inside a table cell can end up within an outer prefix's marks.
    let mut prefix_depth = 0usize;
    let mut characters = marked.chars();
    while let Some(ch) = characters.next() {
        match ch {
            PUSH => {
                let mut style = stack.last().cloned().unwrap_or_default();
                if let Some(change) = characters.next().and_then(|number| {
                    changes.get((number as u32).wrapping_sub(STYLE_BASE) as usize)
                }) {
                    change.apply(&mut style);
                }
                stack.push(style);
            }
            POP => {
                if stack.len() > 1 {
                    stack.pop();
                }
            }
            RAW_START => {
                switch(&mut current, &Style::default(), &mut out);
                for raw in characters.by_ref().take_while(|raw| *raw != RAW_END) {
                    out.push(raw);
                }
            }
            '\u{5}' => prefix_depth += 1,
            '\u{6}' => prefix_depth = prefix_depth.saturating_sub(1),
            '\n' => {
                switch(&mut current, &Style::default(), &mut out);
                out.push('\n');
            }
            _ => {
                let plain = Style::default();
                let wanted = if prefix_depth > 0 {
                    &plain
                } else {
                    stack.last().unwrap_or(&plain)
                };
                switch(&mut current, wanted, &mut out);
                out.push(ch);
            }
        }
    }
    switch(&mut current, &Style::default(), &mut out);
    out
}

fn switch(current: &mut Style, wanted: &Style, out: &mut String) {
    if current == wanted {
        return;
    }
    let look = |style: &Style| Style {
        link: None,
        ..style.clone()
    };
    if look(current) != look(wanted) {
        out.push_str(&wanted.settings());
    }
    if current.link != wanted.link {
        match &wanted.link {
            Some(target) => out.push_str(&format!("\x1b]8;;{target}\x1b\\")),
            None => out.push_str(LINK_END),
        }
    }
    current.clone_from(wanted);
}

/// Whether a line has nothing to see, not even a sequence of highlighted code.
fn is_only_styles(marked: &str) -> bool {
    !marked.contains(RAW_START) && visible(marked).is_empty()
}

/// Text with its markers removed.
fn visible(marked: &str) -> String {
    let mut out = String::new();
    let mut characters = marked.chars();
    while let Some(ch) = characters.next() {
        match ch {
            PUSH => {
                characters.next();
            }
            RAW_START => for _ in characters.by_ref().take_while(|raw| *raw != RAW_END) {},
            '\u{0}'..='\u{9}' | '\u{b}'..='\u{1f}' => {}
            _ => out.push(ch),
        }
    }
    out
}

/// Rebuild a line whose markers must not count as text.
fn marked_line(line: &str) -> Doc {
    let mut result = Doc::empty();
    let mut text = String::new();
    let mut characters = line.chars();
    while let Some(ch) = characters.next() {
        let marker = match ch {
            PUSH => characters.next().map(|number| format!("{PUSH}{number}")),
            POP | '\u{5}' | '\u{6}' => Some(ch.to_string()),
            RAW_START => {
                let raw: String = characters
                    .by_ref()
                    .take_while(|raw| *raw != RAW_END)
                    .collect();
                result.push(Doc::text(&std::mem::take(&mut text)));
                result.push(Doc::zero_width(&format!("{RAW_START}{raw}{RAW_END}")));
                None
            }
            _ => {
                text.push(ch);
                None
            }
        };
        if let Some(marker) = marker {
            result.push(Doc::text(&std::mem::take(&mut text)));
            result.push(Doc::control(&marker));
        }
    }
    result.then(Doc::text(&text))
}

/// Split rendered text into lines that each open and close their own styles.
fn balanced_lines(marked: &str) -> Vec<String> {
    let mut open: Vec<char> = Vec::new();
    let mut lines = Vec::new();
    for line in marked.split('\n') {
        let mut out: String = open.iter().flat_map(|number| [PUSH, *number]).collect();
        let mut characters = line.chars();
        while let Some(ch) = characters.next() {
            match ch {
                PUSH => {
                    if let Some(number) = characters.next() {
                        open.push(number);
                        out.extend([PUSH, number]);
                    }
                }
                POP => {
                    open.pop();
                    out.push(POP);
                }
                _ => out.push(ch),
            }
        }
        out.extend(open.iter().map(|_| POP));
        lines.push(out);
    }
    lines
}

/// Break a line that is too long even without a space to break at.
fn cut(line: &str, width: usize) -> Vec<String> {
    let mut out = String::new();
    let mut used = 0;
    let mut characters = line.chars();
    while let Some(ch) = characters.next() {
        match ch {
            PUSH => {
                out.push(ch);
                out.extend(characters.next());
            }
            RAW_START => {
                out.push(ch);
                for raw in characters.by_ref() {
                    out.push(raw);
                    if raw == RAW_END {
                        break;
                    }
                }
            }
            // Prefix marks stay, so that a quote bar keeps its plain style.
            POP | '\u{5}' | '\u{6}' => out.push(ch),
            _ => {
                let size = text_width(ch.encode_utf8(&mut [0; 4]));
                if used + size > width && used > 0 {
                    out.push('\n');
                    used = 0;
                }
                out.push(ch);
                used += size;
            }
        }
    }
    balanced_lines(&out)
}

/// Text whose lines all end in the same column; nothing if it has no text.
fn aligned_right(content: &Doc, width: usize) -> Doc {
    let marked = content.render_with(None, PREFIX_START, PREFIX_END);
    let mut lines = balanced_lines(&marked);
    while lines.last().is_some_and(|line| visible(line).is_empty()) {
        lines.pop();
    }
    let mut result = Doc::empty();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            result.push("\n");
        }
        let gap = width.saturating_sub(text_width(&visible(line)));
        result.push(Doc::text(&" ".repeat(gap)));
        result.push(marked_line(line));
    }
    result
}

struct Renderer<'a> {
    options: &'a FormatOptions,
    /// Formulas that stay TeX, each with the reason.
    math_errors: Vec<(String, String)>,
    /// Width available to tables.
    columns: usize,
    changes: Vec<Change>,
    /// Each note, and whether it is in a table cell.
    notes: Vec<(Vec<Block>, bool)>,
    active_note: Option<usize>,
    in_link: bool,
    in_definition: bool,
    capitals: bool,
    in_figure: bool,
    in_cell: bool,
    error: Option<FormatError>,
}

/// Whether the blocks end in a list that closes its last line. A bullet list
/// does so only through the list that ends it.
fn closes_line(blocks: &[Block]) -> bool {
    match blocks.last() {
        Some(Block::OrderedList(..) | Block::DefinitionList(_)) => true,
        Some(Block::BulletList(items)) => items.last().is_some_and(|item| closes_line(item)),
        Some(Block::Div(_, children)) => closes_line(children),
        _ => false,
    }
}

/// Gaps that one cell may add to its width by spanning columns.
const MAX_CELL_GAPS: usize = 10_000;

impl Renderer<'_> {
    /// The title, subtitle, authors and date, centered above a rule.
    fn title_block(&mut self, document: &Document) -> crate::layout::Doc {
        let options = self.options;
        let user = &options.template.variables;
        // The metadata is numbered in the order of its names, in which its
        // notes are written.
        let mut fields = BTreeMap::new();
        for (name, value) in &document.metadata {
            let text = match value {
                MetaValue::List(values) if name == "author" => {
                    let is_text = |value: &MetaValue| {
                        !matches!(
                            value,
                            MetaValue::Map(_) | MetaValue::List(_) | MetaValue::Bool(_)
                        )
                    };
                    let are_texts = values.iter().all(is_text);
                    let lines = stack(self.meta_texts(values));
                    if are_texts { lines } else { Doc::empty() }
                }
                value => self.meta_text(value),
            };
            fields.insert(name.as_str(), text);
        }
        let mut field = |name: &str| fields.remove(name).unwrap_or_default();
        let mut field = |name: &str| {
            let own = user.texts(name).into_iter();
            if user.value(name).is_some() {
                stack(own.map(|text| Doc::from(text.render(None))))
            } else {
                field(name)
            }
        };
        let (title, subtitle) = (field("title"), field("subtitle"));
        let (authors, date) = (field("author"), field("date"));
        let title = if title.is_empty() {
            title
        } else {
            self.styled(Change::Bold, title)
        };
        let date = if date.is_empty() {
            date
        } else {
            self.styled(Change::Italic, date)
        };
        let columns = self.options.columns;
        let mut lines = Vec::new();
        for part in [title.above(subtitle), authors, date] {
            if part.is_empty() {
                continue;
            }
            let marked = part.render_with(wrap_columns(self.options), PREFIX_START, PREFIX_END);
            lines.extend(marked.trim_end_matches('\n').split('\n').map(str::to_owned));
            lines.push(String::new());
        }
        if lines.is_empty() {
            return crate::layout::Doc::default();
        }
        lines.push("─".repeat(RULE_WIDTH));
        if self.options.wrap != WrapMode::Auto {
            return crate::layout::text(&lines.join("\n"));
        }
        for line in &mut lines {
            let margin = columns.saturating_sub(marked_line(line).offset()) / 2;
            // The margin goes before the marker that turns the style on.
            line.insert_str(
                0,
                &format!("{PREFIX_START}{}{PREFIX_END}", " ".repeat(margin)),
            );
        }
        crate::layout::text(&lines.join("\n"))
    }

    fn meta_text(&mut self, value: &MetaValue) -> Doc {
        match value {
            MetaValue::String(text) => self.inlines(&template::words(text)),
            MetaValue::Inlines(inlines) => self.inlines(inlines),
            MetaValue::Blocks(blocks) => self.blocks(blocks).chomp_blank(),
            MetaValue::Bool(_) => Doc::empty(),
            // These are no text, but their notes count.
            MetaValue::List(values) => {
                self.meta_texts(values);
                Doc::empty()
            }
            MetaValue::Map(values) => {
                self.meta_texts(values.values());
                Doc::empty()
            }
        }
    }

    fn meta_texts<'m>(&mut self, values: impl IntoIterator<Item = &'m MetaValue>) -> Vec<Doc> {
        let texts = values.into_iter().map(|value| self.meta_text(value));
        texts.collect()
    }

    fn styled(&mut self, change: Change, content: Doc) -> Doc {
        // Without contents there is no style, and a space before it still ends
        // the line. A link stays.
        if content.is_empty() && !matches!(change, Change::Link(..)) {
            return content;
        }
        let number = u32::try_from(self.changes.len())
            .ok()
            .and_then(|index| char::from_u32(STYLE_BASE + index.min(0xfffd)))
            .unwrap_or('\u{f0000}');
        if self.changes.len() < 0xfffe {
            self.changes.push(change);
        }
        Doc::control(&format!("{PUSH}{number}"))
            .then(content)
            .then(Doc::control(&POP.to_string()))
    }

    fn blocks(&mut self, blocks: &[Block]) -> Doc {
        let mut result = Doc::empty();
        for block in blocks {
            if !result.is_empty() && matches!(block, Block::CodeBlock(_, text) if text.is_empty()) {
                continue;
            }
            let rendered = self.block(block);
            result = result.above_blank(rendered);
        }
        result
    }

    fn block(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => self.inlines(inlines),
            Block::LineBlock(lines) => stack(lines.iter().map(|line| {
                if line.is_empty() {
                    Doc::blank()
                } else {
                    self.inlines(line)
                }
            })),
            Block::Header(level, attr, title) => self.heading(*level, attr, title),
            Block::CodeBlock(attr, text) => self.code_block(attr, text),
            Block::RawBlock(format, text) if format == "ansi" => {
                Doc::text(&sanitize_terminal_text(text))
            }
            Block::RawBlock(..) => Doc::empty(),
            Block::HorizontalRule => Doc::cr().then("─".repeat(RULE_WIDTH)).then(Doc::blank()),
            Block::BlockQuote(children) => {
                let content = self.blocks(children).chomp_blank();
                if content.is_empty() {
                    Doc::empty()
                } else {
                    Doc::cr().then(content.prefixed("│ ")).then(Doc::blank())
                }
            }
            Block::Div(_, children) => self.blocks(children),
            Block::BulletList(items) => {
                let ends_in_list = items.last().is_some_and(|item| closes_line(item));
                let rendered: Vec<Doc> = items
                    .iter()
                    .map(|item| self.blocks(item).trim_blank().chomp_blank().hang(2, "• "))
                    .collect();
                let list = join(rendered, &Doc::blank());
                if ends_in_list {
                    list.then(Doc::blank())
                } else {
                    list
                }
            }
            Block::OrderedList(attributes, items) => {
                let markers = markers(*attributes, items.len());
                self.ordered_items(&markers, items).then(Doc::blank())
            }
            Block::DefinitionList(items) => self.definition_list(items),
            Block::Figure(_, caption, content) => self.figure(caption, content),
            Block::Table(table) => self.table(table),
        }
    }

    fn heading(&mut self, level: i64, attr: &Attr, title: &[Inline]) -> Doc {
        let change = || {
            if (1..=2).contains(&level) {
                Change::Bold
            } else {
                Change::Italic
            }
        };
        let outer = std::mem::replace(&mut self.capitals, level == 1);
        let content = self.inlines(title);
        self.capitals = outer;
        let content = self.styled(change(), content);
        let number = self
            .options
            .number_sections
            .then(|| crate::passes::section_number(attr))
            .flatten()
            .map(str::to_owned);
        let content = match number {
            Some(number) => self
                .styled(change(), number.into())
                .then(Doc::space())
                .then(content),
            None => content,
        };
        if self.in_definition {
            content
        } else if self.active_note.is_some() {
            content.then(Doc::text("\n"))
        } else {
            Doc::blank().then(content).then(Doc::blank())
        }
    }

    fn ordered_items(&mut self, markers: &[String], items: &[Vec<Block>]) -> Doc {
        let widest = markers
            .iter()
            .map(|marker| text_width(marker))
            .max()
            .unwrap_or(0);
        let items: Vec<Doc> = items
            .iter()
            .zip(markers)
            .map(|(item, marker)| {
                let content = self.blocks(item).chomp_blank();
                let start = format!("{marker:>widest$}");
                let start = if content.is_empty() {
                    start
                } else {
                    format!("{start} ")
                };
                content.hang(widest + 1, start)
            })
            .collect();
        join(items, &Doc::blank())
    }

    fn definition_list(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) -> Doc {
        let terms: Vec<Doc> = items
            .iter()
            .map(|(term, _)| {
                let content = self.inlines(term);
                self.styled(Change::Bold, content)
            })
            .collect();
        let widest = terms.iter().map(Doc::offset).max().unwrap_or(0);
        // Wide terms are all put above their definitions.
        let is_hanging = widest * 10 <= self.columns * 3;
        let mut result = Doc::empty();
        for ((term, definitions), label) in items.iter().zip(terms) {
            let mut content = Doc::empty();
            for blocks in definitions {
                let outer = std::mem::replace(&mut self.in_definition, true);
                let rendered = self.blocks(blocks);
                self.in_definition = outer;
                content = content.above_blank(rendered);
            }
            let rendered = if is_hanging {
                let start = aligned_right(&label, widest);
                if start.is_empty() && content.is_empty() {
                    Doc::control(EMPTY_ITEM)
                } else if content.is_empty() {
                    start
                } else {
                    content.hang(widest + 1, start.then(Doc::space()))
                }
            } else {
                let label = if self.options.wrap == WrapMode::Auto
                    && leading_space_before_wide_word(&[Block::Plain(term.clone())], self.columns)
                {
                    Doc::text("\n").then(label)
                } else {
                    label
                };
                label.above(content.nest(4))
            };
            result = result.above_blank(rendered);
        }
        result.then(Doc::blank())
    }

    fn figure(&mut self, caption: &Caption, content: &[Block]) -> Doc {
        let outer = std::mem::replace(&mut self.in_figure, true);
        let body = match content {
            // An image alone is not followed by the reset that ends a paragraph.
            [Block::Plain(inlines) | Block::Para(inlines)]
                if matches!(inlines.as_slice(), [Inline::Image(..)]) =>
            {
                "[image]".into()
            }
            _ => {
                let mut result = Doc::empty();
                for block in content {
                    let rendered = self.block(block);
                    result = result.above_blank(rendered);
                }
                result
            }
        };
        self.in_figure = outer;
        let caption = self
            .inlines(&crate::wiki::blocks_to_inlines(&caption.long))
            .chomp_blank()
            .nest(2);
        body.above_blank(caption)
    }

    fn note_section(&mut self) -> Doc {
        let mut index = 0;
        let mut contents = Vec::new();
        while index < self.notes.len() {
            let (note, in_cell) = std::mem::take(&mut self.notes[index]);
            let outer_note = self.active_note.replace(index);
            self.in_cell = in_cell;
            contents.push(self.blocks(&note));
            self.active_note = outer_note;
            index += 1;
        }
        self.in_cell = false;
        if contents.is_empty() {
            return Doc::empty();
        }
        let widest = contents.len().to_string().len() + 1;
        let items: Vec<Doc> = contents
            .into_iter()
            .enumerate()
            .map(|(index, content)| {
                let marker = format!("{}.", index + 1);
                let start = if content.is_empty() {
                    format!("{marker:>widest$}")
                } else {
                    format!("{marker:>widest$} ")
                };
                content.hang(widest + 1, start)
            })
            .collect();
        let indent = match self.options.wrap {
            WrapMode::None | WrapMode::Preserve => 0,
            WrapMode::Auto => self.options.columns.saturating_sub(RULE_WIDTH) / 2,
        };
        Doc::text(&format!("{}{}", " ".repeat(indent), "─".repeat(RULE_WIDTH)))
            .above_blank(join(items, &Doc::blank()).nest(2))
    }

    fn code_block(&mut self, attr: &Attr, text: &str) -> Doc {
        let is_numbered = attr
            .classes
            .iter()
            .any(|class| matches!(class.as_str(), "numberLines" | "number-lines"));
        if !matches!(
            self.options.syntax_highlighting,
            SyntaxHighlighting::None | SyntaxHighlighting::Idiomatic
        ) && !self.in_cell
        {
            let tokens = crate::highlight::tokenize_classes(
                &self.options.syntax_definition,
                &attr.classes,
                text,
            )
            .unwrap_or_else(|message| {
                self.error
                    .get_or_insert_with(|| FormatError::new("ansi", message));
                None
            });
            if tokens.is_some() || is_numbered {
                let palette = Palette::of(&self.options.syntax_highlighting);
                return highlighted(attr, tokens, text, is_numbered, &palette);
            }
        }
        let (text, ending) = match text.strip_suffix('\n') {
            Some(text) => (text, Doc::text("\n")),
            None => (text, Doc::empty()),
        };
        let content = Doc::text(&sanitize_terminal_text(text));
        let content = self.styled(Change::CodeBlock, content).then(ending);
        // Code in a table cell is not indented.
        if self.in_cell {
            content
        } else {
            content.nest(4)
        }
    }

    fn table(&mut self, table: &Table) -> Doc {
        let count = table.columns.len();
        let gaps = count.saturating_sub(1);
        let available = self.columns.saturating_sub(gaps);
        let share = |width: f64| (width.clamp(0.0, MAX_SHARE) * available as f64) as usize;
        let given: usize = table
            .columns
            .iter()
            .filter_map(|column| column.width.map(share))
            .sum();
        let open = table
            .columns
            .iter()
            .filter(|column| column.width.is_none())
            .count();
        // Columns without a width divide what the others leave.
        let rest = available.saturating_sub(given) / open.max(1);
        let widths: Vec<usize> = table
            .columns
            .iter()
            .map(|column| column.width.map_or(rest, share))
            .collect();
        let rule = || {
            // A column without any width has no gap either.
            let lines = widths.iter().filter(|width| **width > 0);
            join(
                lines.map(|width| Doc::from("─".repeat(*width))),
                &Doc::space(),
            )
        };
        let caption = self
            .inlines(&crate::wiki::blocks_to_inlines(&table.caption.long))
            .chomp_blank()
            .nest(2);
        let mut result = Doc::empty();
        result = result.above(self.rows(&table.head.rows, &widths));
        result = result.above(rule());
        for body in &table.bodies {
            result = result
                .above(self.rows(&body.intermediate_head, &widths))
                .above(self.rows(&body.body_rows, &widths));
        }
        result = result.above(rule());
        result = result.above(self.rows(&table.foot.rows, &widths));
        result.above_blank(caption)
    }

    fn rows(&mut self, rows: &[Row], columns: &[usize]) -> Doc {
        let mut result = Doc::empty();
        for (row, starts) in rows
            .iter()
            .zip(crate::context::cell_columns(rows, columns.len()))
        {
            // Columns covered from above stay empty.
            let mut cells = Vec::new();
            let mut widths = Vec::new();
            let mut column = 0;
            for (cell, start) in row.cells.iter().zip(starts) {
                while column < start {
                    widths.push(columns.get(column).copied().unwrap_or(0));
                    cells.push(None);
                    column += 1;
                }
                let asked = usize::try_from(cell.column_span).unwrap_or(1).max(1);
                let span = asked.min(columns.len().max(1));
                let covered: Vec<usize> = columns.iter().skip(start).take(span).copied().collect();
                // A gap belongs to every column that the cell asks for, also past
                // the last one. No line is that wide, so the number is bounded.
                let gaps = (asked - 1).min(MAX_CELL_GAPS);
                widths.push(covered.iter().sum::<usize>() + gaps);
                cells.push(Some(cell));
                column = start + span;
            }
            result = result.above(self.row(&cells, &widths));
        }
        result
    }

    fn row(&mut self, row: &[Option<&Cell>], widths: &[usize]) -> Doc {
        let mut cells = Vec::new();
        for (cell, width) in row.iter().zip(widths) {
            let Some(cell) = cell else {
                cells.push((Alignment::Default, Vec::new()));
                continue;
            };
            let outer = std::mem::replace(&mut self.in_cell, true);
            let content = self.blocks(&cell.blocks).chomp_layout();
            self.in_cell = outer;
            let marked = content.render_with(Some(*width), PREFIX_START, PREFIX_END);
            let lines: Vec<String> = balanced_lines(&marked)
                .iter()
                .flat_map(|line| cut(line, *width))
                .collect();
            cells.push((cell.alignment, lines));
        }
        let height = cells
            .iter()
            .map(|(_, lines)| lines.len())
            .max()
            .unwrap_or(0);
        // A column with any text is at least one wide.
        let widths: Vec<usize> = cells
            .iter()
            .zip(widths)
            .map(|((_, lines), width)| {
                let has_text = lines.iter().any(|line| !visible(line).is_empty());
                (*width).max(usize::from(has_text))
            })
            .collect();
        let lines = (0..height).map(|line| {
            let mut out = Doc::empty();
            for (index, ((alignment, cell), width)) in cells.iter().zip(&widths).enumerate() {
                let text = cell.get(line).map_or("", String::as_str);
                if index > 0 {
                    out.push(" ");
                }
                let gap = width.saturating_sub(text_width(&visible(text)));
                let lead = match alignment {
                    // An empty line inside the cell is aligned like the others.
                    _ if text.is_empty() && (cell.len() < 2 || line >= cell.len()) => 0,
                    Alignment::Right => gap,
                    Alignment::Center => gap / 2,
                    Alignment::Left | Alignment::Default => 0,
                };
                out.push(Doc::text(&" ".repeat(lead)));
                out.push(marked_line(text));
                if index + 1 < cells.len() {
                    out.push(Doc::text(&" ".repeat(gap - lead)));
                }
            }
            out
        });
        stack(lines.collect::<Vec<_>>())
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        let mut result = Doc::empty();
        for inline in inlines {
            result.push(self.inline(inline));
        }
        result
    }

    fn script(&mut self, children: &[Inline], shift: fn(char) -> Option<char>) -> Doc {
        match shifted(children, shift) {
            Some(shifted) => self.inlines(&shifted),
            // Links and styles have no raised or lowered form.
            None => self.inlines(children).inside("(", ")"),
        }
    }

    fn wrapped(&mut self, change: Change, children: &[Inline]) -> Doc {
        let content = self.inlines(children);
        self.styled(change, content)
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(text) => Doc::text(&self.text(text)),
            Inline::Space | Inline::SoftBreak => Doc::space(),
            Inline::LineBreak => Doc::cr(),
            Inline::Emph(children) => self.wrapped(Change::Italic, children),
            Inline::Strong(children) => self.wrapped(Change::Bold, children),
            Inline::Underline(children) => self.wrapped(Change::Underline, children),
            Inline::Strikeout(children) => self.wrapped(Change::Strike, children),
            Inline::Superscript(children) => self.script(children, superscript),
            Inline::Subscript(children) => self.script(children, subscript),
            Inline::SmallCaps(children) | Inline::Cite(_, children) | Inline::Span(_, children) => {
                self.inlines(children)
            }
            Inline::Quoted(kind, children) => {
                let (open, close) = quotation_marks(*kind);
                self.inlines(children).inside(open, close)
            }
            Inline::Code(_, text) => {
                let text = self.text(text);
                let mut content = Doc::from(" ");
                let words = text.split(is_haskell_space);
                for (index, word) in words.filter(|word| !word.is_empty()).enumerate() {
                    if index > 0 {
                        content.push(Doc::space());
                    }
                    content.push(Doc::text(word));
                }
                self.styled(Change::Code, content.then(" "))
            }
            Inline::Math(kind, source) => match crate::texmath::tex_to_inlines(source) {
                Ok(inlines) => self.inlines(&inlines),
                Err(error) => {
                    self.math_errors.push((source.clone(), error));
                    let mark = if *kind == MathType::DisplayMath {
                        "$$"
                    } else {
                        "$"
                    };
                    Doc::text(&self.text(&format!("{mark}{source}{mark}")))
                }
            },
            Inline::RawInline(format, text) if format == "ansi" => Doc::text(&self.text(text)),
            Inline::RawInline(..) => Doc::empty(),
            Inline::Link(_, children, target) => {
                if self.in_link {
                    self.inlines(children)
                } else {
                    // Control characters could end the terminal sequence early.
                    let address: String = target
                        .url
                        .chars()
                        .filter(|ch| !ch.is_control() || *ch == '\n')
                        .collect();
                    self.in_link = true;
                    let content = self.inlines(children);
                    self.in_link = false;
                    self.styled(Change::Link(address), content)
                }
            }
            Inline::Image(..) if self.in_figure => "[image]".into(),
            Inline::Image(_, alt, _) => {
                let open = self.text("[image: ");
                self.inlines(alt).inside(open, "]")
            }
            Inline::Note(content) => {
                let index = match self.active_note {
                    Some(index) => index + 1,
                    None => {
                        self.notes.push((content.clone(), self.in_cell));
                        self.notes.len()
                    }
                };
                index
                    .to_string()
                    .chars()
                    .filter_map(superscript)
                    .collect::<String>()
                    .into()
            }
        }
    }

    fn text(&self, text: &str) -> String {
        let text = sanitize_terminal_text(text);
        if self.capitals {
            text.to_uppercase()
        } else {
            text
        }
    }
}

const RULE_WIDTH: usize = 20;
/// Limit on the width a document can give a column, in lines.
const MAX_SHARE: f64 = 8.0;

fn markers(attributes: ListAttributes, count: usize) -> Vec<String> {
    let is_roman = matches!(
        attributes.style,
        ListNumberStyle::LowerRoman | ListNumberStyle::UpperRoman
    );
    let mut counter = OrderedListCounter::new(ListAttributes {
        style: match attributes.style {
            ListNumberStyle::Example => ListNumberStyle::Decimal,
            style => style,
        },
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
            marker
        })
        .collect()
}

/// Code with colors, each token between its own setting and a reset.
fn highlighted(
    attr: &Attr,
    tokens: Option<Vec<Token>>,
    text: &str,
    is_numbered: bool,
    palette: &Palette<'_>,
) -> Doc {
    let settings = |kind| terminal_settings(palette.token_look(kind));
    let plain = terminal_settings(palette.block_look());
    let raw = |sequence: &str| Doc::zero_width(&format!("{RAW_START}{sequence}{RAW_END}"));
    let start = attr
        .key_values
        .iter()
        .find(|(key, _)| key == "startFrom")
        .and_then(|(_, value)| value.trim().parse::<i64>().ok())
        .unwrap_or(1);
    let has_language = tokens.is_some();
    let mut lines = crate::latex::engine::token_lines(tokens, text);
    if text.is_empty() {
        lines.clear();
    } else if !has_language {
        // Without a language every line is one token, also an empty one.
        for line in lines.iter_mut().filter(|line| line.is_empty()) {
            line.push(Token {
                kind: TokenKind::Normal,
                text: String::new(),
            });
        }
    }
    let mut result = raw(&format!("{RESET}{plain}"));
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            result.push(Doc::text("\n"));
        }
        if is_numbered {
            let number = start.saturating_add(index as i64);
            result.push(raw(&terminal_settings(palette.line_number_look())));
            result.push(format!("{number}"));
            result.push(raw(&plain));
            result.push("\t");
        }
        for token in line {
            result.push(raw(&settings(token.kind)));
            result.push(Doc::text(&sanitize_terminal_text(&token.text)));
            result.push(raw(&plain));
        }
    }
    result.then(raw(RESET)).nest(4)
}
