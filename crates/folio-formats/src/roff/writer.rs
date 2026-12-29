//! Rendering shared by the man and ms writers.
//!
//! Text is escaped so that it cannot act as a request: a leading control
//! character is guarded wherever a line may break, and backslashes and quotes
//! become glyph names.

use crate::highlight::TokenKind;
use crate::highlight::looks::Palette;
use crate::latex::engine::{attribute, has_class, token_lines, without_notes};
use crate::math::UnconvertedMath;
use crate::registry::{ExtensionOverride, FormatError, FormatOptions, SyntaxHighlighting};
use crate::template;
use crate::tex_layout::{Doc, stack};
use crate::tiki::identifiers::ascii_residue;
use crate::walk;
use crate::writer::{OrderedListCounter, WrapMode};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Inline, ListAttributes, ListNumberStyle, MathType, QuoteType,
    Row, Table,
};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Dialect {
    Man,
    Ms,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Font {
    bold: bool,
    italic: bool,
    monospace: bool,
}

impl Font {
    fn request(self) -> Doc {
        let mut name = String::new();
        if self.monospace {
            name.push('C');
        }
        if self.bold {
            name.push('B');
        }
        if self.italic {
            name.push('I');
        }
        if !self.bold && !self.italic {
            name.push('R');
        }
        format!("\\f[{name}]").into()
    }
}

/// Characters that would act on a request or start an equation by their number,
/// which gropdf prints in the outline as the character.
fn request_argument(text: &str) -> String {
    text.replace('\\', "\\[u005C]")
        .replace('"', "\\[u0022]")
        .replace('@', "\\[u0040]")
}

/// The name of a destination in ASCII: letters lose their accents and other
/// characters become their numbers.
fn destination_name(identifier: &str) -> String {
    let mut name = String::with_capacity(identifier.len());
    for ch in identifier.chars() {
        match ascii_residue(ch) {
            Some(ch) if ch != '/' && !ch.is_ascii_control() => name.push(ch),
            _ if ch == 'ı' => name.push('i'),
            _ => name.push_str(&format!("_u{}_", u32::from(ch))),
        }
    }
    request_argument(&name)
}

/// Text for a PostScript string: UTF-16 with a byte order mark if plain ASCII
/// does not do. A byte that is no plain character or would act on the string,
/// the request or eqn is an octal escape.
fn postscript_outline(text: &str) -> String {
    if text.is_ascii() && !text.contains(['"', '(', ')', '\\']) {
        return request_argument(text);
    }
    let mut outline = "\\376\\377".to_owned();
    for unit in text.encode_utf16() {
        let [high, low] = unit.to_be_bytes();
        outline.push_str(&format!("\\{high:03o}"));
        if high == 0 && (b' '..=b'~').contains(&low) && !b"()\\\"@".contains(&low) {
            outline.push(char::from(low));
        } else {
            outline.push_str(&format!("\\{low:03o}"));
        }
    }
    outline
}

pub(crate) struct Roff<'a> {
    options: &'a FormatOptions,
    dialect: Dialect,
    font: Font,
    small_caps: bool,
    /// The next paragraph starts a run and takes no indent.
    first_paragraph: bool,
    /// Man notes in order of appearance, written at the end.
    end_notes: Vec<Vec<Block>>,
    end_note_count: usize,
    /// Ms notes waiting for the end of the current word.
    pending_notes: Vec<Vec<Block>>,
    heading_bold: bool,
    in_definition_term: bool,
    error: Option<FormatError>,
    features: Features,
    unconverted_math: &'a UnconvertedMath,
    /// Renders titles as plain text for the outline of a PDF file.
    outline: Option<&'a mut ConversionContext>,
}

/// Width that relative column widths refer to, in ens.
const LINE_LENGTH: f64 = 70.0;

impl template::FragmentWriter for Roff<'_> {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<crate::layout::Doc, FormatError> {
        Ok(self.line(inlines).chomp().into())
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<crate::layout::Doc, FormatError> {
        Ok(Roff::blocks(self, blocks).chomp().into())
    }
}

/// What the template needs to know about the output.
#[derive(Clone, Copy, Default)]
pub(crate) struct Features {
    pub highlighting: bool,
    pub inline_math: bool,
    pub tables: bool,
    /// The output ends in a line that has nothing but a space, which the
    /// template keeps.
    pub ends_in_space_line: bool,
}

impl<'a> Roff<'a> {
    pub fn new(
        options: &'a FormatOptions,
        dialect: Dialect,
        unconverted_math: &'a UnconvertedMath,
    ) -> Self {
        Self {
            options,
            dialect,
            font: Font::default(),
            small_caps: false,
            first_paragraph: true,
            end_notes: Vec::new(),
            end_note_count: 0,
            pending_notes: Vec::new(),
            outline: None,
            heading_bold: false,
            in_definition_term: false,
            error: None,
            features: Features::default(),
            unconverted_math,
        }
    }

    pub fn with_outline(mut self, context: &'a mut ConversionContext) -> Self {
        self.outline = Some(context);
        self
    }

    pub fn render(self, blocks: &[Block]) -> Result<String, FormatError> {
        self.render_with(blocks, &mut Features::default())
    }

    pub fn has_tables(&self) -> bool {
        self.features.tables
    }

    /// Render and tell what the output needs, including what was rendered
    /// before.
    pub fn render_with(
        mut self,
        blocks: &[Block],
        features: &mut Features,
    ) -> Result<String, FormatError> {
        let mut document = self.blocks(blocks);
        let notes = std::mem::take(&mut self.end_notes);
        if !notes.is_empty() {
            document = document.above(".SH NOTES");
        }
        // Like the reference, leave out the text of notes within notes.
        for (index, note) in notes.iter().enumerate() {
            let content = self.blocks(note);
            document = document
                .above(format!(".SS [{}]", index + 1))
                .above(content);
        }
        let width = (self.options.wrap == WrapMode::Auto).then_some(self.options.columns);
        *features = self.features;
        features.ends_in_space_line = document.ends_in_space_line();
        match self.error {
            Some(error) => Err(error),
            None => Ok(document.render(width)),
        }
    }

    fn is_man(&self) -> bool {
        self.dialect == Dialect::Man
    }

    fn has_pdf_links(&self) -> bool {
        self.options.pdf_engine.is_some()
    }

    /// The macros of pdfroff put the outline into PostScript strings, which
    /// need UTF-16. gropdf reads the text itself.
    fn has_postscript_outline(&self) -> bool {
        let engine = self.options.pdf_engine.as_deref().map(Path::new);
        engine.and_then(Path::file_stem) == Some(OsStr::new("pdfroff"))
    }

    fn blocks(&mut self, blocks: &[Block]) -> Doc {
        let mut result = Doc::empty();
        let mut after_heading = false;
        for block in blocks {
            let rendered = match block {
                Block::Para(inlines) if self.is_man() && after_heading => self.sentences(inlines),
                _ => self.block(block),
            };
            after_heading = matches!(block, Block::Header(..));
            result = result.above(rendered);
        }
        result
    }

    fn block(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) => self.sentences(inlines),
            Block::Para(inlines) => self.paragraph(inlines),
            Block::LineBlock(lines) => {
                self.first_paragraph = true;
                self.paragraph(&lines.join(&Inline::LineBreak))
            }
            Block::Header(level, attr, title) => self.heading(*level, attr, title),
            Block::CodeBlock(attr, text) => self.code_block(attr, text),
            Block::RawBlock(format, text) => {
                let name = if self.is_man() { "man" } else { "ms" };
                if format == name {
                    Doc::text(text)
                } else {
                    Doc::empty()
                }
            }
            Block::HorizontalRule => {
                self.first_paragraph = false;
                if self.is_man() {
                    Doc::from(".PP").above("   *   *   *   *   *")
                } else {
                    ".HLINE".into()
                }
            }
            Block::BlockQuote(children) => {
                self.first_paragraph = true;
                let content = self.blocks(children);
                self.first_paragraph = true;
                let (open, close) = if self.is_man() {
                    (".RS", ".RE")
                } else {
                    (".QS", ".QE")
                };
                Doc::from(open).above(content).above(close)
            }
            Block::Div(attr, children) if !self.is_man() && has_class(attr, "csl-bib-body") => {
                self.references(attr, children)
            }
            Block::Div(attr, children) if !self.is_man() && has_class(attr, "csl-entry") => {
                self.reference_entry(children)
            }
            Block::Div(attr, children) => {
                self.first_paragraph = true;
                let anchor = self.anchor(&attr.identifier);
                let content = self.blocks(children);
                self.first_paragraph = true;
                anchor.above(content)
            }
            Block::BulletList(items) => {
                let result = stack(
                    items
                        .iter()
                        .filter(|item| !item.is_empty())
                        .map(|item| self.bullet_item(item))
                        .collect::<Vec<_>>(),
                );
                self.first_paragraph = true;
                result
            }
            Block::OrderedList(attributes, items) => self.ordered_list(*attributes, items),
            Block::DefinitionList(items) => {
                let result = stack(
                    items
                        .iter()
                        .map(|(term, definitions)| self.definition(term, definitions))
                        .collect::<Vec<_>>(),
                );
                self.first_paragraph = true;
                result
            }
            Block::Figure(_, caption, content) => self.figure(caption, content),
            Block::Table(table) => self.table(table),
        }
    }

    /// A bibliography, with the macros that set its spacing and indentation.
    fn references(&mut self, attr: &Attr, children: &[Block]) -> Doc {
        let spaced = attr
            .key_values
            .iter()
            .find(|(name, _)| name == "entry-spacing")
            .and_then(|(_, value)| value.trim().parse::<i64>().ok())
            .is_some_and(|spacing| spacing > 0);
        let request = if has_class(attr, "hanging-indent") {
            ".XP"
        } else {
            ".LP"
        };
        let mut macros = Doc::from(".nr PI 3n").above(".de CSLENTRY");
        if spaced {
            macros = macros.above(".sp");
        }
        for line in ["..", ".de CSLP", request, ".."] {
            macros = macros.above(line);
        }
        self.first_paragraph = true;
        let anchor = self.anchor(&attr.identifier);
        let content = self.blocks(children);
        self.first_paragraph = true;
        anchor.above(macros).above(content)
    }

    fn reference_entry(&mut self, children: &[Block]) -> Doc {
        let mut entry = Doc::from(".CSLENTRY");
        for block in children {
            let part = match block {
                Block::Para(inlines) | Block::Plain(inlines) => self.reference_text(inlines),
                block => self.block(block),
            };
            entry = entry.above(part);
        }
        self.first_paragraph = true;
        entry
    }

    /// The text of a bibliography entry. Its parts that a style displays apart
    /// start paragraphs of their own.
    fn reference_text(&mut self, inlines: &[Inline]) -> Doc {
        let is_part = |inline: &Inline, class| matches!(inline, Inline::Span(attr, _) if attr.classes == [class]);
        let is_apart =
            |inline: &Inline| is_part(inline, "csl-block") || is_part(inline, "csl-left-margin");
        let next = |inlines: &[Inline]| inlines.iter().position(is_apart).unwrap_or(inlines.len());
        let (before, mut rest) = inlines.split_at(next(inlines));
        let mut entry = if before.is_empty() && !rest.is_empty() {
            Doc::default()
        } else {
            Doc::from(".CSLP").above(self.inlines(before_part(before, rest)))
        };
        while let [first @ Inline::Span(attr, part), after @ ..] = rest {
            let (text, following) = after.split_at(next(after));
            let text = before_part(text, following);
            entry = if has_class(attr, "csl-left-margin")
                && after
                    .first()
                    .is_some_and(|after| is_part(after, "csl-right-inline"))
            {
                let label = Doc::from(".IP \"").then(self.inlines(part)).then("\" 5");
                entry.above(label).above(self.inlines(text))
            } else {
                let whole = [std::slice::from_ref(first), text].concat();
                entry.above(".LP").above(self.inlines(&whole))
            };
            rest = following;
        }
        entry
    }

    fn paragraph(&mut self, inlines: &[Inline]) -> Doc {
        let request = if !self.is_man() && self.first_paragraph {
            ".LP"
        } else {
            ".PP"
        };
        self.first_paragraph = false;
        Doc::from(request).above(self.sentences(inlines))
    }

    fn heading(&mut self, level: i64, attr: &Attr, title: &[Inline]) -> Doc {
        self.first_paragraph = true;
        if self.is_man() {
            let request = if level == 1 { ".SH " } else { ".SS " };
            return Doc::from(request).then(self.inlines(title).nowrap());
        }
        let is_numbered = self.options.number_sections && !has_class(attr, "unnumbered");
        let request = if is_numbered { ".NH" } else { ".SH" };
        let outer = self.font;
        self.font.bold = true;
        self.heading_bold = true;
        let title: Vec<Inline> = title
            .iter()
            .map(|inline| {
                if *inline == Inline::LineBreak {
                    Inline::Space
                } else {
                    inline.clone()
                }
            })
            .collect();
        let content = self.line(&crate::layout::blocks::one_line(&title));
        self.record_plain_math_failures(&title);
        let mut heading = Doc::from(format!("{request} {level}")).above(content);
        if self.has_pdf_links() {
            let (outline_number, contents_number) = if is_numbered {
                ("\\*[SN]  ", "\\*[SN]\\~\\~")
            } else {
                ("", "")
            };
            // The text of a note does not fit into an argument of a request.
            let title = without_notes(&title);
            let outline = self.outline_text(&title);
            heading = heading
                .above(format!(".pdfhref O {level} \"{outline_number}{outline}\""))
                .above(self.anchor(&attr.identifier));
            let is_listed =
                usize::try_from(level).is_ok_and(|level| level <= self.options.toc_depth);
            if self.options.table_of_contents && is_listed {
                let indent = "\t".repeat(usize::try_from(level).unwrap_or(0));
                let target = destination_name(&attr.identifier);
                let target = self.escape(&attr.identifier);
                let recorded = self.unconverted_math.len();
                let entry = Doc::from(format!(" -- \"{indent}{contents_number}"))
                    .then(self.line(&crate::layout::blocks::one_line(&title)).nowrap())
                    .then("\"");
                // The formulas of the heading are recorded already.
                self.unconverted_math.truncate(recorded);
                heading = heading
                    .above(".XS")
                    .above(format!(".pdfhref L -D \"{target}\" \\"))
                    .above(entry)
                    .above(".XE");
            }
        }
        self.heading_bold = false;
        self.font = outer;
        heading
    }

    /// Pandoc writes each heading as plain text too, and warns when a formula
    /// has no plain form although `eqn` can show it.
    fn record_plain_math_failures(&self, title: &[Inline]) {
        let mut blocks = [Block::Plain(title.to_vec())];
        walk::blocks(&mut blocks, &mut |part| {
            if let walk::Part::Inline(Inline::Math(kind, source)) = part
                && crate::texmath::tex_to_eqn(source, *kind == MathType::DisplayMath).is_ok()
                && let Err(reason) = crate::texmath::tex_to_inlines(source)
            {
                self.unconverted_math.record(source, reason);
            }
        });
    }

    /// A title as plain text on one line. A backslash or a quotation mark would
    /// act on the request, and eqn runs what stands between two `@` as its own
    /// commands, which can read files. So they are written as numbers.
    fn outline_text(&mut self, title: &[Inline]) -> String {
        let Some(context) = self.outline.as_deref_mut() else {
            return String::new();
        };
        let options = FormatOptions {
            wrap: WrapMode::None,
            // Pandoc's own plain text leaves struck text unmarked here.
            extensions: vec![ExtensionOverride {
                name: "strikeout".into(),
                enabled: false,
            }],
            ..FormatOptions::default()
        };
        let mut blocks = [Block::Plain(title.to_vec())];
        // Formulas without a plain form are recorded already, so they are text here.
        walk::blocks(&mut blocks, &mut |part| {
            if let walk::Part::Inline(inline) = part
                && let Inline::Math(kind, source) = inline
                && crate::texmath::tex_to_inlines(source).is_err()
            {
                let mark = if *kind == MathType::DisplayMath {
                    "$$"
                } else {
                    "$"
                };
                *inline = Inline::Str(format!("{mark}{source}{mark}"));
            }
        });
        match crate::md::writer::fragment("plain", &blocks, &options, context) {
            Ok(text) => {
                let line = text.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
                if self.has_postscript_outline() {
                    postscript_outline(&line)
                } else {
                    request_argument(&line)
                }
            }
            Err(error) => {
                self.error.get_or_insert(error);
                String::new()
            }
        }
    }

    fn anchor(&self, identifier: &str) -> Doc {
        if self.is_man() || !self.has_pdf_links() || identifier.is_empty() {
            return Doc::empty();
        }
        format!(".pdfhref M \"{}\"", destination_name(identifier)).into()
    }

    fn code_block(&mut self, attr: &Attr, text: &str) -> Doc {
        self.first_paragraph = true;
        let mut tokens = self.tokens(attr, text);
        let has_language = tokens.is_some();
        if tokens.is_none()
            && !self.is_man()
            && self.options.syntax_highlighting != SyntaxHighlighting::None
            && crate::highlight::numbers_lines(&self.options.syntax_definition, &attr.classes, text)
        {
            self.features.highlighting |= !text.is_empty();
            tokens = Some(vec![crate::highlight::Token {
                kind: TokenKind::Normal,
                text: text.to_owned(),
            }]);
        }
        let is_highlighted = tokens.is_some();
        let mut lines = Vec::new();
        for line in token_lines(tokens, text) {
            let mut out = String::new();
            if line.is_empty() && is_highlighted && !has_language && !text.is_empty() {
                // Without a language every line is one token, also an empty one.
                out.push_str(&ms_token(TokenKind::Normal, ""));
            }
            for token in &line {
                let mut content = self.escape(&token.text);
                if out.is_empty() && content.starts_with('.') && (self.is_man() || !is_highlighted)
                {
                    content.insert_str(0, "\\&");
                }
                if !is_highlighted {
                    out.push_str(&content);
                } else if self.is_man() {
                    match man_font(self.options, token.kind) {
                        Some(font) => out.push_str(&format!("\\f[{font}]{content}\\f[R]")),
                        None => out.push_str(&content),
                    }
                } else {
                    out.push_str(&ms_token(token.kind, &content));
                }
            }
            lines.push(out);
        }
        if !self.is_man() && is_highlighted && text.starts_with('.') {
            lines[0].insert_str(0, "\\&");
        }
        if self.is_man() && is_highlighted {
            // Lines without a token are blank lines, which merge.
            lines.dedup_by(|next, line| next.is_empty() && line.is_empty());
        }
        let mut content = Doc::text(&lines.join("\n"));
        if !text.is_empty() && (self.is_man() || !is_highlighted) {
            // Also a last line that is empty ends.
            content.push(Doc::text("\n"));
        }
        if self.is_man() {
            return Doc::from(".IP").above(".EX").above(content).above(".EE");
        }
        Doc::from(".IP")
            .above(".nf")
            .above("\\f[C]")
            .above(content)
            .above("\\f[]")
            .above(".fi")
    }

    fn tokens(&mut self, attr: &Attr, text: &str) -> Option<Vec<crate::highlight::Token>> {
        if matches!(
            self.options.syntax_highlighting,
            SyntaxHighlighting::None | SyntaxHighlighting::Idiomatic
        ) {
            return None;
        }
        match crate::highlight::tokenize_classes(
            &self.options.syntax_definition,
            &attr.classes,
            text,
        ) {
            Ok(tokens) => {
                self.features.highlighting |= tokens.is_some() && !text.is_empty();
                tokens
            }
            Err(message) => {
                let format = if self.is_man() { "man" } else { "ms" };
                self.error
                    .get_or_insert_with(|| FormatError::new(format, message));
                None
            }
        }
    }

    fn indented(&mut self, columns: usize, blocks: &[Block]) -> Doc {
        if blocks.is_empty() {
            return Doc::empty();
        }
        let content = self.blocks(blocks);
        Doc::from(format!(".RS {columns}"))
            .above(content)
            .above(".RE")
    }

    fn bullet_item(&mut self, item: &[Block]) -> Doc {
        let columns = if self.is_man() { 2 } else { 3 };
        if let [Block::Plain(first) | Block::Para(first), rest @ ..] = item {
            let first = self.sentences(first);
            let rest = self.indented(columns, rest);
            return Doc::from(format!(".IP \\(bu {columns}"))
                .above(first)
                .above(rest);
        }
        let (first, rest) = item.split_at(item.len().min(1));
        let first = self.blocks(first);
        let content = first.above(self.blocks(rest));
        Doc::from(format!("\\(bu .RS {columns}"))
            .above(content)
            .above(".RE")
    }

    fn ordered_list(&mut self, attributes: ListAttributes, items: &[Vec<Block>]) -> Doc {
        // Numbered examples count like any other list.
        let style = match attributes.style {
            ListNumberStyle::Example => ListNumberStyle::Decimal,
            style => style,
        };
        let mut counter = OrderedListCounter::new(ListAttributes {
            style,
            ..attributes
        });
        let is_roman = matches!(
            style,
            ListNumberStyle::LowerRoman | ListNumberStyle::UpperRoman
        );
        let mut number = attributes.start;
        let markers: Vec<String> = items
            .iter()
            .map(|_| {
                let marker = counter.next_marker();
                let is_blank = is_roman && number <= 0;
                number = number.saturating_add(1);
                if is_blank {
                    // There is no Roman zero.
                    marker.replace(|ch: char| ch.is_ascii_digit() || ch == '-', "")
                } else {
                    marker
                }
            })
            .collect();
        let widest = markers
            .iter()
            .map(|marker| marker.chars().count())
            .max()
            .unwrap_or(0);
        let (pad, columns, rest_columns) = if self.is_man() {
            (widest, widest + 1, 4)
        } else {
            (widest + 1, widest + 2, widest + 2)
        };
        let mut result = Doc::empty();
        for (item, marker) in items.iter().zip(markers) {
            if item.is_empty() {
                continue;
            }
            let label = format!(".IP \"{marker:>pad$}\" {columns}");
            let (first, rest) = item.split_at(1);
            let content = match first {
                [Block::Plain(inlines) | Block::Para(inlines)] => self.sentences(inlines),
                _ => self.blocks(first),
            };
            let rest = self.indented(rest_columns, rest);
            result = result.above(label).above(content).above(rest);
        }
        self.first_paragraph = true;
        result
    }

    fn definition(&mut self, term: &[Inline], definitions: &[Vec<Block>]) -> Doc {
        let first_paragraph = self.first_paragraph;
        if self.is_man() {
            let term = self.line(term);
            let blocks: Vec<Block> = definitions.iter().flatten().cloned().collect();
            let mut result = Doc::from(".TP").above(term.nowrap());
            if let Some((first, rest)) = blocks.split_first() {
                let first = match first {
                    Block::Plain(inlines) | Block::Para(inlines) => self.sentences(inlines),
                    other => self.block(other),
                };
                result = result.above(first);
                if !rest.is_empty() {
                    let rest = self.blocks(rest);
                    result = result.above(Doc::from(".RS").above(rest).above(".RE"));
                }
            }
            return result;
        }
        self.font.bold = !self.font.bold;
        let start = self.font.request();
        let term: Vec<Inline> = if term.contains(&Inline::LineBreak) {
            term.iter()
                .map(|inline| match inline {
                    Inline::Space | Inline::SoftBreak | Inline::LineBreak => {
                        Inline::Str(" ".to_owned())
                    }
                    inline => inline.clone(),
                })
                .collect()
        } else {
            term.to_vec()
        };
        let outer_definition_term = self.in_definition_term;
        self.in_definition_term = true;
        let label = self.line(&term).nowrap();
        self.in_definition_term = outer_definition_term;
        self.font.bold = !self.font.bold;
        let label = start.then(label).then(self.font.request());
        let mut result = label.inside(".IP \"", "\" 3");
        for blocks in definitions {
            let mut rest: &[Block] = &[];
            if let Some((first, others)) = blocks.split_first() {
                rest = others;
                let first = match first {
                    Block::Plain(inlines) | Block::Para(inlines) => self.sentences(inlines),
                    other => self.block(other),
                };
                result = result.above(first);
            }
            self.first_paragraph = first_paragraph;
            let rest = self.blocks(rest);
            result = result.above(".RS 3").above(rest).above(".RE");
        }
        result
    }

    fn figure(&mut self, caption: &Caption, content: &[Block]) -> Doc {
        if !self.is_man()
            && let [Block::Plain(inlines)] = content
            && let [Inline::Image(attr, _, target)] = inlines.as_slice()
        {
            self.first_paragraph = true;
            let caption = self.blocks(&caption.long);
            let height = caption.render(None).split('\n').count();
            self.first_paragraph = true;
            return self
                .graphic(attr, &target.url)
                .unwrap_or_else(|| {
                    format!(
                        "\\\" .IMAGE \"{}\"{}",
                        self.image_address(&target.url, true),
                        points(attr)
                    )
                    .into()
                })
                .above(format!(".ce {height}"))
                .above(caption)
                .above(".sp 1");
        }
        self.first_paragraph = true;
        let content = self.blocks(content);
        self.first_paragraph = true;
        if self.is_man() {
            content.above(self.blocks(&caption.long))
        } else {
            content
        }
    }

    /// Images groff can include itself.
    fn graphic(&self, attr: &Attr, target: &str) -> Option<Doc> {
        let lower = target.to_ascii_lowercase();
        let request = if lower.ends_with(".ps") || lower.ends_with(".eps") {
            ".PSPIC"
        } else if lower.ends_with(".pdf") {
            ".PDFPIC"
        } else {
            return None;
        };
        Some(
            format!(
                "{request} \"{}\"{}",
                self.image_address(target, false),
                points(attr)
            )
            .into(),
        )
    }

    fn table(&mut self, table: &Table) -> Doc {
        self.features.tables = true;
        let caption = crate::wiki::blocks_to_inlines(&table.caption.long);
        let caption = self.line(&caption);
        let has_widths = table
            .columns
            .iter()
            .any(|column| column.width.is_some_and(|width| width > 0.0));
        let widths: Vec<Option<String>> = table
            .columns
            .iter()
            .map(|column| {
                has_widths.then(|| format!("{:.1}n", column.width.unwrap_or(0.0) * LINE_LENGTH))
            })
            .collect();
        let spec: Vec<String> = table
            .columns
            .iter()
            .zip(&widths)
            .map(|(column, width)| {
                let letter = match column.alignment {
                    Alignment::Right => "r",
                    Alignment::Center => "c",
                    Alignment::Left | Alignment::Default => "l",
                };
                match width {
                    Some(width)
                        if self.is_man() || column.width.is_some_and(|width| width > 0.0) =>
                    {
                        format!("{letter}w({width})")
                    }
                    _ => letter.to_owned(),
                }
            })
            .collect();
        let ruled = !self.is_man() && has_widths;
        let mut content = Doc::from(format!("{}.", spec.join(" ")));
        let head_widths = vec![None; widths.len()];
        let mut head = expand_spans(&table.head.rows, table.columns.len());
        let empty_first_head_row = head
            .first()
            .is_some_and(|row| row.iter().all(|cell| cell.is_empty()));
        head.retain(|row| row.iter().any(|cell| !cell.is_empty()));
        if !head.is_empty() {
            let rest = head.split_off(1);
            content = content.above(self.rows(&head, &head_widths));
            if !empty_first_head_row {
                content = content.above("_");
            }
            content = content.above(self.rows(&rest, if ruled { &widths } else { &head_widths }));
        }
        let body = expand_after_head(table);
        content = content.above(self.rows(&body, if ruled { &widths } else { &head_widths }));
        self.first_paragraph = true;
        let start = Doc::from(".PP").above(caption);
        if self.is_man() {
            return start
                .above(".TS")
                .above("tab(@);")
                .above(content)
                .above(".TE");
        }
        let mut result = start.above(".na");
        if ruled {
            result = result.above(".nr LLold \\n[LL]");
        }
        result = result
            .above(".TS")
            .above("delim(@@) tab(\t);")
            .above(content)
            .above(".TE");
        if ruled {
            result = result.above(".nr LL \\n[LLold]");
        }
        result.above(".ad")
    }

    fn rows(&mut self, rows: &[Vec<&[Block]>], widths: &[Option<String>]) -> Doc {
        let separator = if self.is_man() { "T}@T{" } else { "T}\tT{" };
        let mut result = Doc::empty();
        for row in rows {
            result = result.above("T{");
            for (index, blocks) in row.iter().enumerate() {
                if index > 0 {
                    result = result.above(separator);
                }
                if let Some(Some(width)) = widths.get(index) {
                    result = result.above(format!(".nr LL {width}"));
                }
                let cell = self.blocks(blocks);
                result = result.above(cell);
            }
            result = result.above("T}");
        }
        result
    }

    /// Text with each sentence on its own line, as roff expects.
    fn sentences(&mut self, inlines: &[Inline]) -> Doc {
        let mut content = self.line(inlines);
        content.break_after(ends_sentence);
        content
    }

    /// Inlines that end their line, with the notes they refer to.
    fn line(&mut self, inlines: &[Inline]) -> Doc {
        self.inlines(inlines).then(self.flush_notes(Doc::empty()))
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        let mut result = Doc::empty();
        let mut after_space = false;
        for inline in inlines {
            let is_space = matches!(inline, Inline::Space | Inline::SoftBreak);
            if is_space && after_space && self.in_definition_term {
                // These spaces do not merge.
                result.push(Doc::control(""));
            }
            result.push(self.inline(inline));
            after_space = is_space;
        }
        result
    }

    /// Notes collected since the last space, or `otherwise` without any.
    fn flush_notes(&mut self, otherwise: Doc) -> Doc {
        let notes = std::mem::take(&mut self.pending_notes);
        if notes.is_empty() {
            return otherwise;
        }
        let mut result = Doc::cr();
        // As in Pandoc, the last note comes first.
        for note in notes.into_iter().rev() {
            let content = match note.split_first() {
                Some((Block::Para(first), rest)) => {
                    let first = self.sentences(first);
                    first.above(self.blocks(rest))
                }
                _ => self.blocks(&note),
            };
            result.push(Doc::from(".FS").above(content).above(".FE"));
            result.push(Doc::cr());
        }
        result
    }

    fn styled(&mut self, children: &[Inline], change: impl FnOnce(&mut Font)) -> Doc {
        let outer = self.font;
        change(&mut self.font);
        let start = self.font.request();
        let content = self.inlines(children);
        self.font = outer;
        start.then(content).then(outer.request())
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(text) => self.string(text),
            // At the start of a line a backslash keeps the space.
            Inline::Space | Inline::SoftBreak if self.is_man() => {
                Doc::after_break("\\").then(Doc::space())
            }
            Inline::Space => self.flush_notes(Doc::space()),
            Inline::SoftBreak => {
                let space = match self.options.wrap {
                    WrapMode::Preserve => Doc::cr(),
                    WrapMode::Auto | WrapMode::None => Doc::space(),
                };
                self.flush_notes(space)
            }
            Inline::LineBreak if self.is_man() => Doc::cr().then(".PD 0\n.P\n.PD").then(Doc::cr()),
            Inline::LineBreak => Doc::cr().then(".br").then(Doc::cr()),
            Inline::Emph(children) | Inline::Underline(children) => {
                self.styled(children, |font| font.italic = !font.italic)
            }
            Inline::Strong(children) if self.heading_bold => {
                self.styled(children, |font| font.bold = true)
            }
            Inline::Strong(children) => self.styled(children, |font| font.bold = !font.bold),
            Inline::Strikeout(children) => {
                let content = self.inlines(children);
                if self.is_man() {
                    content.inside("[STRIKEOUT:", "]")
                } else {
                    content.inside("\\m[strikecolor]", "\\m[]")
                }
            }
            Inline::Superscript(children) => {
                let content = self.inlines(children);
                if self.is_man() {
                    content.inside("^", "^")
                } else {
                    content.inside("\\*{", "\\*}")
                }
            }
            Inline::Subscript(children) => {
                let content = self.inlines(children);
                if self.is_man() {
                    content.inside("~", "~")
                } else {
                    content.inside("\\*<", "\\*>")
                }
            }
            Inline::SmallCaps(children) => {
                let is_small = !self.is_man();
                let outer = std::mem::replace(&mut self.small_caps, is_small);
                let content = self.inlines(children);
                self.small_caps = outer;
                content
            }
            Inline::Quoted(kind, children) => {
                let content = self.inlines(children);
                match kind {
                    QuoteType::SingleQuote => content.inside("`", "'"),
                    QuoteType::DoubleQuote => content.inside("\\(lq", "\\(rq"),
                }
            }
            Inline::Cite(_, children) | Inline::Span(_, children) => self.inlines(children),
            Inline::Code(attr, text) => self.inline_code(attr, text),
            Inline::Math(kind, source) => {
                self.features.inline_math |= *kind == MathType::InlineMath;
                self.math(*kind, source)
            }
            Inline::RawInline(format, text) => {
                let name = if self.is_man() { "man" } else { "ms" };
                if format == name {
                    Doc::text(text)
                } else {
                    Doc::empty()
                }
            }
            Inline::Link(_, children, target) => self.link(children, &target.url),
            Inline::Image(_, alt, target) if self.is_man() => {
                let default = [Inline::Str("image".into())];
                let alt = if alt.is_empty()
                    || matches!(alt.as_slice(), [Inline::Str(text)] if text.is_empty())
                    || matches!(alt.as_slice(), [Inline::Str(text)] if text == &target.url)
                {
                    &default
                } else {
                    alt.as_slice()
                };
                self.link(alt, &target.url).inside("[IMAGE: ", "]")
            }
            Inline::Image(attr, alt, target) => match self.graphic(attr, &target.url) {
                Some(graphic) => Doc::cr().then(graphic).then(Doc::cr()),
                None => Doc::cr()
                    .then(Doc::text(&format!(
                        "[IMAGE: {}] \\\" \"{}\"{}",
                        self.escape(&crate::layout::blocks::stringify(alt)),
                        self.image_address(&target.url, true),
                        points(attr)
                    )))
                    .then(Doc::cr()),
            },
            Inline::Note(content) => {
                if self.is_man() {
                    self.end_notes.push(content.clone());
                    self.end_note_count += 1;
                    format!("[{}]", self.end_note_count).into()
                } else {
                    self.pending_notes.push(content.clone());
                    "\\**".into()
                }
            }
        }
    }

    fn string(&self, text: &str) -> Doc {
        let content = if self.small_caps {
            small_caps(&self.escape(text))
        } else {
            self.escape(text)
        };
        let content = Doc::text(&content);
        if text.starts_with('.') {
            Doc::after_break("\\&").then(content)
        } else {
            content
        }
    }

    fn inline_code(&mut self, attr: &Attr, text: &str) -> Doc {
        let content = match self.tokens(attr, text) {
            Some(tokens) if !self.is_man() => token_lines(Some(tokens), text)
                .iter()
                .map(|line| {
                    line.iter()
                        .map(|token| ms_token(token.kind, &self.escape(&token.text)))
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n"),
            _ => self.escape(text),
        };
        let outer = self.font;
        self.font.monospace = true;
        let start = self.font.request();
        self.font = outer;
        start.then(Doc::text(&content)).then(outer.request())
    }

    fn math(&mut self, kind: MathType, source: &str) -> Doc {
        let is_display = kind == MathType::DisplayMath;
        let unconverted_math = self.unconverted_math;
        let fallback = |writer: &Self, mark: &str, reason| {
            unconverted_math.record(source, reason);
            Doc::text(&writer.escape(&format!("{mark}{source}{mark}")))
        };
        if !self.is_man() {
            return match crate::texmath::tex_to_eqn(source, is_display) {
                Ok(formula) if is_display => Doc::cr()
                    .then(".EQ")
                    .above(Doc::text(&formula))
                    .above(".EN")
                    .then(Doc::cr()),
                Ok(formula) => Doc::text(&format!("@{formula}@")),
                Err(reason) if is_display => Doc::cr()
                    .then(".RS 3")
                    .above(fallback(self, "$$", reason))
                    .above(".RE"),
                Err(reason) => fallback(self, "$", reason),
            };
        }
        let content = match crate::texmath::tex_to_inlines(source) {
            Ok(inlines) => self.inlines(&inlines),
            Err(reason) => fallback(self, if is_display { "$$" } else { "$" }, reason),
        };
        if is_display {
            Doc::cr().then(".RS").above(content).above(".RE")
        } else {
            content
        }
    }

    fn link(&mut self, children: &[Inline], target: &str) -> Doc {
        if self.is_man() {
            let Some(scheme) = link_scheme(target) else {
                return self.inlines(children);
            };
            let (open, close, address) = if scheme == "mailto" {
                (".MT", ".ME", &target["mailto:".len()..])
            } else {
                (".UR", ".UE", target)
            };
            let decoded_address = crate::latex::escape::percent_decode(address);
            let is_bare = matches!(
                children,
                [Inline::Str(text)]
                    if text == address
                        || (address.is_ascii()
                            && decoded_address.is_ascii()
                            && text.as_str() == decoded_address.as_str())
            );
            let content = if is_bare {
                Doc::empty()
            } else {
                self.inlines(children)
            };
            return Doc::from("\\c")
                // An address that is empty leaves no space behind the request.
                .above(format!("{open} {address}").trim_end())
                .above(content)
                .above(format!("{close} \\c"))
                .then(Doc::cr());
        }
        let content = self.inlines(&crate::layout::blocks::one_line(children));
        if !self.has_pdf_links() {
            return content;
        }
        let (kind, destination) = match target.strip_prefix('#') {
            Some(identifier) => ("L", destination_name(identifier)),
            None => ("W", self.escape_url(target)),
        };
        Doc::from("\\c")
            .above(format!(
                ".pdfhref {kind} -D \"{destination}\" -A \"\\c\" \\"
            ))
            .above(content.nowrap().inside(" -- \"", "\""))
            .then(Doc::cr())
            .then("\\&")
    }

    fn escape_url(&self, url: &str) -> String {
        let mut encoded = String::with_capacity(url.len());
        for ch in url.chars() {
            if !ch.is_ascii_graphic() || "\"\\<>|{}^`@".contains(ch) {
                let mut buffer = [0; 4];
                for byte in ch.encode_utf8(&mut buffer).bytes() {
                    encoded.push_str(&format!("%{byte:02X}"));
                }
            } else {
                encoded.push(ch);
            }
        }
        encoded
    }

    /// The address of an image, as it stands in a comment. What acts as a
    /// request or an escape elsewhere is guarded: a line break in the address
    /// ends the comment.
    fn image_address(&self, address: &str, in_comment: bool) -> String {
        let guarded = |text: &str| text.replace('\\', "\\(rs").replace('"', "\\(dq");
        let mut lines = address.split('\n');
        let first = lines.next().unwrap_or_default();
        let mut out = if in_comment {
            first.to_owned()
        } else {
            guarded(first)
        };
        for line in lines {
            out.push('\n');
            if line.starts_with(['.', '\'']) {
                out.push_str("\\&");
            }
            out.push_str(&guarded(line));
        }
        out
    }

    /// Escape text. A period after a line break inside the text would start a
    /// request, such as `.so`, which includes a file.
    pub(crate) fn escape(&self, text: &str) -> String {
        self.escape_text(text, self.options.markup.ascii)
    }

    fn escape_text(&self, text: &str, ascii: bool) -> String {
        let mut out = String::with_capacity(text.len());
        for ch in text.chars() {
            out.push_str(match ch {
                '.' if out.ends_with('\n') => "\\&.",
                '"' => "\\(dq",
                '\'' => "\\(aq",
                '-' if self.is_man() => "\\-",
                '@' => "\\(at",
                '\\' => "\\(rs",
                '^' => "\\(ha",
                '`' => "\\(ga",
                '~' => "\\(ti",
                '\u{a0}' => "\\ ",
                '\u{2013}' => "\\(en",
                '\u{2014}' => "\\(em",
                '\u{2018}' => "\\(oq",
                '\u{2019}' => "\\(cq",
                '\u{201c}' => "\\(lq",
                '\u{201d}' => "\\(rq",
                '\u{2026}' => "\\&...",
                _ if ascii && !ch.is_ascii() => {
                    let name = super::glyphs::glyph_name(ch)
                        .map_or_else(|| format!("u{:04X}", u32::from(ch)), str::to_owned);
                    out.push_str(&if name.len() == 2 {
                        format!("\\({name}")
                    } else {
                        format!("\\C'{name}'")
                    });
                    continue;
                }
                _ => {
                    out.push(ch);
                    continue;
                }
            });
        }
        out
    }
}

fn ends_sentence(text: &str) -> bool {
    let mut characters = text.chars();
    if let (Some(initial), Some('.'), None) =
        (characters.next(), characters.next(), characters.next())
        && initial.is_uppercase()
    {
        return false;
    }
    let text = text.strip_suffix([')', ']']).unwrap_or(text);
    text.ends_with(['.', '?', '!', '\u{2026}'])
}

/// The scheme of an absolute link that is valid as it stands.
fn link_scheme(target: &str) -> Option<&str> {
    let (scheme, rest) = target.split_once(':')?;
    let is_valid = crate::rst::is_uri(target)
        && !rest
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || "\"\\<>|{}^`".contains(ch))
        && rest.matches('#').count() < 2
        && rest.split('%').skip(1).all(|escaped| {
            let digits = escaped.as_bytes().get(..2);
            digits.is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
        });
    (is_valid && has_valid_brackets_and_port(rest)).then_some(scheme)
}

/// Brackets only stand around an IPv6 address, and a port is a number.
fn has_valid_brackets_and_port(rest: &str) -> bool {
    let Some(rest) = rest.strip_prefix("//") else {
        return !rest.contains(['[', ']']);
    };
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let host = authority
        .split_once('@')
        .map_or(authority, |(_, host)| host);
    let after_address = match host.strip_prefix('[') {
        Some(address) => address.split_once(']').map(|(_, port)| port),
        None => Some(host),
    };
    !path.contains(['[', ']'])
        && after_address.is_some_and(|host| {
            let port = host.split_once(':').map_or("", |(_, port)| port);
            !host.contains(['@', '[', ']']) && port.bytes().all(|digit| digit.is_ascii_digit())
        })
}

/// Width and height arguments in points.
fn points(attr: &Attr) -> String {
    let mut out = String::new();
    let width = attribute(attr, "width");
    let height = attribute(attr, "height");
    let value = |length: &str| -> Option<u64> {
        let split = length
            .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
            .unwrap_or(length.len());
        let (number, unit) = length.split_at(split);
        if number.starts_with('.') {
            return None;
        }
        let number: f64 = number.parse().ok()?;
        // Pandoc converts with rounded factors, and to whole pixels.
        let inches = match unit.trim() {
            "" | "px" => number.floor() / 96.0,
            "in" | "inch" => number,
            "cm" => number * 0.393_700_787,
            "mm" => number * 0.039_370_078_7,
            "pt" => number / 72.0,
            "pc" => number / 6.0,
            "em" => number * 11.0 / 64.0,
            "%" => 0.0,
            _ => return None,
        };
        // Saturates for absurd sizes.
        Some((inches * 72.0) as u64)
    };
    if let Some(width) = width.and_then(value) {
        out.push_str(&format!(" \"{width}p\""));
        if let Some(height) = height.and_then(value) {
            out.push_str(&format!(" \"{height}p\""));
        }
    }
    out
}

/// The font for a token of a style, unless it is the regular one.
fn man_font(options: &FormatOptions, kind: TokenKind) -> Option<&'static str> {
    if kind == TokenKind::Normal {
        return None;
    }
    let look = Palette::of(&options.syntax_highlighting).token_look(kind);
    match (look.bold, look.italic || look.underlined) {
        (true, true) => Some("BI"),
        (true, false) => Some("B"),
        (false, true) => Some("I"),
        (false, false) => None,
    }
}

fn ms_token(kind: TokenKind, content: &str) -> String {
    format!("\\*[{} \"{content}\"]", kind.latex_macro())
}

/// Lower-case runs become smaller capitals.
fn small_caps(escaped: &str) -> String {
    let mut out = String::new();
    let mut rest = escaped;
    while let Some(start) = rest.find(char::is_lowercase) {
        // Leave glyph names such as `\(lq` alone.
        if let Some(name) = rest.find("\\(").filter(|name| *name < start) {
            let end = rest.len().min(name + 4);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        let end = rest[start..]
            .find(|ch: char| !ch.is_lowercase())
            .map_or(rest.len(), |length| start + length);
        out.push_str(&rest[..start]);
        out.push_str("\\s-2");
        out.push_str(&rest[start..end].to_uppercase());
        out.push_str("\\s0");
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// The rows below the head as [`expand_spans`] lays them out. A span ends with
/// its group of rows: a body's own heading, its other rows, or the foot.
pub(crate) fn expand_after_head(table: &Table) -> Vec<Vec<&[Block]>> {
    table
        .bodies
        .iter()
        .flat_map(|body| [&body.intermediate_head, &body.body_rows])
        .chain([&table.foot.rows])
        .flat_map(|rows| expand_spans(rows, table.columns.len()))
        .collect()
}

/// Rows with exactly one entry per column; covered positions are empty.
pub(crate) fn expand_spans(rows: &[Row], columns: usize) -> Vec<Vec<&[Block]>> {
    let mut covered: BTreeMap<usize, i64> = BTreeMap::new();
    let mut result = Vec::new();
    for row in rows {
        let mut cells: Vec<&[Block]> = Vec::new();
        for cell in &row.cells {
            while covered.contains_key(&cells.len()) {
                cells.push(&[]);
            }
            let span = usize::try_from(cell.column_span)
                .unwrap_or(1)
                .clamp(1, columns.max(1));
            for column in cells.len()..cells.len() + span {
                if cell.row_span > 1 {
                    covered.insert(column, cell.row_span);
                }
            }
            cells.push(&cell.blocks);
            cells.extend(std::iter::repeat_n(&[][..], span - 1));
        }
        // A cell that the spans leave no column for is dropped, as Pandoc's
        // simple table drops it.
        cells.resize(columns, &[]);
        covered.retain(|_, rows| {
            *rows -= 1;
            *rows > 0
        });
        result.push(cells);
    }
    result
}

/// Text without the spaces at its end when a part on its own line follows.
fn before_part<'a>(mut text: &'a [Inline], following: &[Inline]) -> &'a [Inline] {
    while !following.is_empty()
        && let [kept @ .., Inline::Space | Inline::SoftBreak] = text
    {
        text = kept;
    }
    text
}
