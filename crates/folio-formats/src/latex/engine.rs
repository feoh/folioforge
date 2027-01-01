//! Block and inline rendering shared by the LaTeX and Beamer writers.

use super::escape::{self, Context, babel_language, breakable, label};
use crate::extensions::Extensions;
use crate::highlight::{Token, TokenKind};
use crate::registry::{CaptionPosition, FormatOptions, SyntaxHighlighting, TopLevelDivision};
use crate::tex_layout::{Doc, join};
use crate::writer::WrapMode;
use folio_core::model::{
    Attr, Block, Caption, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType,
    QuoteType,
};
use std::borrow::Cow;
use std::collections::BTreeSet;

/// Slide-specific settings; `None` in [`Engine::slides`] means plain LaTeX.
#[derive(Clone, Copy)]
pub(crate) struct Slides {
    pub level: i64,
    pub incremental: bool,
}

crate::template::fragment_writer!(Engine<'_>);

/// Something in the output that needs support in the preamble.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Feature {
    Cancel,
    DeferredNotes,
    Graphics,
    Highlighting,
    LiterateCode,
    MultiRow,
    References,
    Strikeout,
    Subfigures,
    Tables,
    VerbatimInNote,
    ZeroWidthNonJoiner,
}

pub(crate) struct Engine<'a> {
    pub options: &'a FormatOptions,
    pub slides: Option<Slides>,
    /// The next `Div` stands directly on a slide, not in a list or quotation.
    pub(crate) is_div_on_slide: bool,
    /// Whether a frame is open here. Beamer allows a frame in the text of a
    /// speaker note, but not directly in another frame.
    pub(crate) is_in_frame: bool,
    /// Whether the slides are those of a Div with class `section` inside a block.
    pub(crate) is_marked_section: bool,
    /// Whether a `columns` environment is open, which defines `column`.
    pub(crate) is_in_columns: bool,
    /// Whether this is in a list, a quotation, a table, a note or any other
    /// block than a Div.
    is_in_block: bool,
    /// How text is escaped, by the `smart` extension.
    text: Context,
    pub(super) features: BTreeSet<Feature>,
    enumerate_depth: usize,
    in_quote: bool,
    in_note: bool,
    in_citation: bool,
    /// Figure endings omit their terminal break inside a table cell.
    in_table_cell: bool,
    /// Floats are not allowed here.
    in_minipage: bool,
    in_subfigure: bool,
    /// `soul` commands need fragile content boxed.
    in_soul: bool,
    /// Code in captions is fragile.
    in_caption: bool,
    in_heading: bool,
    /// Whether the current line has text other than code. Pandoc keeps this for
    /// the whole document, so the end of a note or of emphasis counts for the
    /// line around it.
    pub(crate) line_has_text: bool,
    /// Notes here become numbered marks whose text follows the block.
    defer_notes: bool,
    deferred_notes: Vec<Doc>,
    /// Notes here are written elsewhere already and leave an empty group.
    pub(super) blanks_notes: bool,
    note_marks: usize,
}

pub(crate) fn has_class(attr: &Attr, name: &str) -> bool {
    attr.classes.iter().any(|class| class == name)
}

pub(crate) fn attribute<'a>(attr: &'a Attr, name: &str) -> Option<&'a str> {
    attr.key_values
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn is_tex(format: &str) -> bool {
    format.eq_ignore_ascii_case("latex") || format.eq_ignore_ascii_case("tex")
}

pub(crate) fn braces(content: Doc) -> Doc {
    content.inside("{", "}")
}

pub(crate) fn command(name: &str, content: Doc) -> Doc {
    content.inside(format!("\\{name}{{"), "}")
}

fn environment(name: &str, content: Doc) -> Doc {
    Doc::from(format!("\\begin{{{name}}}"))
        .above(content)
        .above(format!("\\end{{{name}}}"))
}

fn phantom_label(identifier: &str) -> Doc {
    if identifier.is_empty() {
        return Doc::empty();
    }
    Doc::from(format!(
        "\\protect\\phantomsection\\label{{{}}}",
        label(identifier)
    ))
}

fn starts_nested_section(block: &Block, level: i64) -> bool {
    let Block::Div(attr, children) = block else {
        return false;
    };
    if crate::layout::blocks::stays_container(attr) {
        return false;
    }
    match children.first() {
        Some(Block::Header(inner, ..)) => *inner <= level,
        Some(first) => starts_nested_section(first, level),
        None => false,
    }
}

/// A `Div` that wraps one heading and what belongs to it. The heading then
/// answers to the wrapper's identifier.
pub(crate) struct Section<'b> {
    pub level: i64,
    pub heading: &'b Attr,
    pub title: &'b [Inline],
    pub content: &'b [Block],
}

impl<'b> Section<'b> {
    pub fn of_div(attr: &Attr, children: &'b [Block]) -> Option<Self> {
        let (Block::Header(level, heading, title), content) = children.split_first()? else {
            return None;
        };
        // Notebook cells keep their own target.
        let is_section = !crate::layout::blocks::stays_container(attr)
            && content.iter().all(|block| !starts_section(block, *level));
        is_section.then_some(Self {
            level: *level,
            heading,
            title,
            content,
        })
    }
}

/// Whether a formula starts with an environment that sets a display itself and
/// that TeX does not allow in inline math.
fn starts_display(source: &str) -> bool {
    source
        .trim_start()
        .strip_prefix("\\begin{")
        .and_then(|rest| rest.split_once('}'))
        .is_some_and(|(name, _)| {
            !matches!(name, "math" | "math*") && crate::texmath::is_math_environment(name)
        })
}

/// Whether the block is a heading at `level` or above, or a `Div` that starts
/// with one. Either ends the section before it.
fn starts_section(block: &Block, level: i64) -> bool {
    matches!(block, Block::Header(inner, _, _) if *inner <= level)
        || crate::beamer::wraps_slide(block, level)
}

/// Whether the attributes set a language or a text direction for the content.
pub(crate) fn sets_language(attr: &Attr) -> bool {
    babel_language(attr).is_some() || matches!(attribute(attr, "dir"), Some("rtl" | "ltr"))
}

/// `content` in environments for the language and the direction of its Div or
/// heading, if it has them.
pub(crate) fn in_language(attr: &Attr, content: Doc) -> Doc {
    let content = match babel_language(attr) {
        Some(language) => Doc::from(format!("\\begin{{otherlanguage}}{{{language}}}"))
            .above_blank(content)
            .above_blank("\\end{otherlanguage}"),
        None => content,
    };
    match attribute(attr, "dir") {
        Some("rtl") => environment("RTL", content),
        Some("ltr") => environment("LTR", content),
        _ => content,
    }
}

/// Whether a slide-level heading has any non-heading block after it in a Div.
fn has_slide_body_after_heading(blocks: &[Block], slide_level: i64) -> bool {
    let mut seen_heading = false;
    blocks.iter().any(|block| match block {
        Block::Header(level, _, _) if *level <= slide_level => {
            seen_heading = true;
            false
        }
        _ => seen_heading,
    })
}

impl<'a> Engine<'a> {
    pub fn new(options: &'a FormatOptions, slides: Option<Slides>) -> Self {
        Self {
            options,
            slides,
            is_div_on_slide: false,
            is_in_frame: false,
            is_marked_section: false,
            is_in_columns: false,
            is_in_block: false,
            text: if Extensions::of_writer("latex", options).has("smart") {
                Context::Text
            } else {
                Context::Unsmart
            },
            features: BTreeSet::new(),
            enumerate_depth: 0,
            in_quote: false,
            in_note: false,
            in_citation: false,
            in_table_cell: false,
            in_minipage: false,
            in_subfigure: false,
            in_soul: false,
            in_caption: false,
            in_heading: false,
            line_has_text: false,
            defer_notes: false,
            deferred_notes: Vec::new(),
            blanks_notes: false,
            note_marks: 0,
        }
    }

    pub fn uses(&self, feature: Feature) -> bool {
        self.features.contains(&feature)
    }

    /// Plain text as it is written in paragraphs.
    pub fn escaped(&self, text: &str) -> String {
        if self.options.markup.ascii {
            escape::escape_to_ascii(text, self.text)
        } else {
            escape::escape(text, self.text)
        }
    }

    fn incremental(&self) -> bool {
        self.slides.is_some_and(|slides| slides.incremental)
    }

    pub(super) fn minipage<T>(&mut self, render: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::replace(&mut self.in_minipage, true);
        let result = render(self);
        self.in_minipage = outer;
        result
    }

    pub(super) fn with_table_cell<T>(&mut self, render: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::replace(&mut self.in_table_cell, true);
        let result = render(self);
        self.in_table_cell = outer;
        result
    }

    /// Render something in which `\footnote` does not work, and put the
    /// texts of its notes below it.
    pub(super) fn with_deferred_notes(&mut self, render: impl FnOnce(&mut Self) -> Doc) -> Doc {
        let outer = std::mem::replace(&mut self.defer_notes, true);
        let content = render(self);
        self.defer_notes = outer;
        if outer {
            return content;
        }
        self.deferred_notes.drain(..).fold(content, Doc::above)
    }

    /// Put the texts of all notes that are held back below a finished block,
    /// also those of a term or caption before it.
    fn append_deferred_notes_after_block(&mut self, content: Doc) -> Doc {
        if self.defer_notes || self.in_note {
            return content;
        }
        self.deferred_notes.drain(..).fold(content, Doc::above)
    }

    pub(crate) fn block_with_deferred_notes(&mut self, block: &Block) -> Doc {
        self.line_has_text = false;
        let rendered = self.block(block);
        self.append_deferred_notes_after_block(rendered)
    }

    /// Like [`Engine::blocks`], for the sections of the document. One whose
    /// heading has another language is put in an environment for it.
    pub fn sections(&mut self, blocks: &[Block]) -> Doc {
        let mut result = Doc::empty();
        let mut index = 0;
        while let Some(block) = blocks.get(index) {
            let start = index;
            index += 1;
            self.line_has_text = false;
            let mut consumed_section = false;
            let mut rendered = match block {
                Block::Header(level, attr, _) if has_class(attr, "csl-bib-body") => {
                    let end = blocks[index..]
                        .iter()
                        .position(|next| {
                            matches!(next, Block::Header(next_level, ..) if next_level <= level)
                        })
                        .map_or(blocks.len(), |length| index + length);
                    let language = escape::babel_language(attr);
                    let mut section = blocks[start..end].to_vec();
                    if let Some(Block::Header(_, header_attr, _)) = section.first_mut() {
                        header_attr.classes.retain(|class| class != "csl-bib-body");
                        if language.is_some() {
                            header_attr.key_values.retain(|(key, _)| key != "lang");
                        }
                    }
                    let mut reference_attr = attr.clone();
                    reference_attr.identifier.clear();
                    index = end;
                    consumed_section = true;
                    let content = self.sections(&section);
                    let content = self.reference_content(&reference_attr, content);
                    if let Some(language) = language {
                        Doc::from(format!("\\begin{{otherlanguage}}{{{language}}}"))
                            .above_blank(content)
                            .above_blank("\\end{otherlanguage}")
                    } else {
                        content
                    }
                }
                Block::Div(attr, children)
                    if self.slides.is_none()
                        && !attr.identifier.is_empty()
                        && let Some(section) = Section::of_div(attr, children)
                        && (section.heading.identifier.is_empty()
                            || section.heading.identifier == attr.identifier)
                        && section
                            .content
                            .first()
                            .is_some_and(|block| starts_nested_section(block, section.level)) =>
                {
                    let incremental = crate::writer::div_incremental(attr, self.incremental());
                    self.with_incremental(incremental, |engine| {
                        engine.div_content_with_section_conversion(attr, children, false)
                    })
                }
                _ => self.block(block),
            };
            if !consumed_section
                && let Block::Header(level, attr, _) = block
                && sets_language(attr)
            {
                let end = blocks[index..]
                    .iter()
                    .position(|next| {
                        matches!(next, Block::Header(next, ..) if next <= level)
                            || crate::beamer::wraps_slide(next, *level)
                    })
                    .map_or(blocks.len(), |length| index + length);
                let content = self.sections(&blocks[index..end]);
                rendered = in_language(attr, rendered.above_blank(content));
                index = end;
            }
            let rendered = self.append_deferred_notes_after_block(rendered);
            result = result.above_blank(rendered);
        }
        result
    }

    pub fn blocks(&mut self, blocks: &[Block]) -> Doc {
        blocks.iter().fold(Doc::empty(), |result, block| {
            result.above_blank(self.block_with_deferred_notes(block))
        })
    }

    /// Like [`Engine::blocks`], but the first block counts as part of the line
    /// before it, as Pandoc has it after a caption or the term of a definition.
    /// The texts of notes held back until then do not follow it either.
    fn blocks_on_same_line(&mut self, blocks: &[Block]) -> Doc {
        let Some((first, rest)) = blocks.split_first() else {
            return Doc::empty();
        };
        let first = self.block(first);
        if rest.is_empty() {
            return first;
        }
        let rest = self.blocks(rest);
        first.above_blank(rest)
    }

    pub fn block(&mut self, block: &Block) -> Doc {
        let outer = self.is_in_block;
        self.is_in_block |= !matches!(block, Block::Div(..));
        let content = self.block_content(block);
        self.is_in_block = outer;
        content
    }

    fn block_content(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) => self.inlines(inlines),
            Block::Para(inlines)
                if inlines.is_empty() && self.options.has_extension("empty_paragraphs", false) =>
            {
                "\\hfill\\par".into()
            }
            Block::Para(inlines) => {
                let is_pause = |inline: &Inline| match inline {
                    Inline::Str(text) => text == ".",
                    _ => false,
                };
                if self.slides.is_some()
                    && let [a, Inline::Space, b, Inline::Space, c] = inlines.as_slice()
                    && is_pause(a)
                    && is_pause(b)
                    && is_pause(c)
                {
                    return "\\pause".into();
                }
                self.inlines(inlines)
            }
            Block::LineBlock(lines) => {
                let mut joined = Vec::new();
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        joined.push(Inline::LineBreak);
                    }
                    joined.extend(line.iter().cloned());
                }
                self.inlines(&joined)
            }
            Block::Header(level, attr, title) => self.heading(*level, attr, title),
            Block::CodeBlock(attr, text) => self.code_block(attr, text),
            Block::RawBlock(format, text) => {
                if self.writes_raw(format) {
                    Doc::text(text)
                } else {
                    Doc::empty()
                }
            }
            Block::BlockQuote(children) => self.quote(children),
            Block::Div(attr, children) => self.div(attr, children),
            Block::BulletList(items) => self.list(None, items),
            Block::OrderedList(attributes, items) => self.list(Some(attributes), items),
            Block::DefinitionList(items) => self.definition_list(items),
            Block::HorizontalRule => {
                "\\begin{center}\\rule{0.5\\linewidth}{0.5pt}\\end{center}".into()
            }
            Block::Table(table) => {
                let rendered = self.with_deferred_notes(|engine| engine.table(table));
                if self.defer_notes && !self.in_note {
                    self.deferred_notes.drain(..).fold(rendered, Doc::above)
                } else {
                    rendered
                }
            }
            Block::Figure(attr, caption, content) => self.figure(attr, caption, content),
        }
    }

    fn quote(&mut self, children: &[Block]) -> Doc {
        // On slides, quoting a lone list reverses its incremental setting.
        if let Some(slides) = self.slides
            && let [Block::BulletList(_) | Block::OrderedList(..) | Block::DefinitionList(_)] =
                children
        {
            return self.with_incremental(!slides.incremental, |engine| engine.blocks(children));
        }
        let outer = std::mem::replace(&mut self.in_quote, true);
        let content = self.blocks(children);
        self.in_quote = outer;
        environment("quote", content.chomp_keeping_line_ends())
    }

    pub(crate) fn with_incremental(
        &mut self,
        incremental: bool,
        render: impl FnOnce(&mut Self) -> Doc,
    ) -> Doc {
        let outer = self.slides;
        if let Some(slides) = &mut self.slides {
            slides.incremental = incremental;
        }
        let result = render(self);
        self.slides = outer;
        result
    }

    /// Render content in a `columns` environment.
    pub(crate) fn in_columns(&mut self, attr: &Attr, render: impl FnOnce(&mut Self) -> Doc) -> Doc {
        let outer = std::mem::replace(&mut self.is_in_columns, true);
        let content = render(self);
        self.is_in_columns = outer;
        columns(attr, content)
    }

    /// The content of a Div in the environments for its columns on slides, its
    /// direction and its language, outermost first.
    fn div_environments(&mut self, attr: &Attr, render: impl FnOnce(&mut Self) -> Doc) -> Doc {
        let is_on_slides = self.slides.is_some();
        let render = |engine: &mut Self| {
            let content = in_language(attr, render(engine));
            if is_on_slides && has_class(attr, "column") {
                column(attr, content)
            } else {
                content
            }
        };
        if is_on_slides && has_class(attr, "columns") {
            self.in_columns(attr, render)
        } else {
            render(self)
        }
    }

    fn div(&mut self, attr: &Attr, children: &[Block]) -> Doc {
        if self.slides.is_some() && has_class(attr, "notes") {
            let is_slide_flow = std::mem::take(&mut self.is_div_on_slide);
            let is_in_frame = std::mem::take(&mut self.is_in_frame);
            let content = self.div_environments(attr, |engine| {
                if is_slide_flow {
                    engine.slide_body(children)
                } else {
                    engine.blocks(children)
                }
            });
            self.is_in_frame = is_in_frame;
            return command("note", content.chomp_nested_blank());
        }
        let incremental = crate::writer::div_incremental(attr, self.incremental());
        self.with_incremental(incremental, |engine| engine.div_content(attr, children))
    }

    fn div_content(&mut self, attr: &Attr, children: &[Block]) -> Doc {
        self.div_content_with_section_conversion(attr, children, true)
    }

    fn div_content_with_section_conversion(
        &mut self,
        attr: &Attr,
        children: &[Block],
        convert_section: bool,
    ) -> Doc {
        let is_slide_flow = std::mem::take(&mut self.is_div_on_slide);
        // Elsewhere on a slide, only a Div that is marked as a section is one.
        if self.slides.is_some()
            && !is_slide_flow
            && crate::beamer::is_marked(attr)
            && Section::of_div(attr, children).is_some()
        {
            let outer = std::mem::replace(&mut self.is_marked_section, true);
            let slides = self.slides_from(
                &[Block::Div(attr.clone(), children.to_vec())],
                None,
                false,
                false,
                false,
            );
            self.is_marked_section = outer;
            return slides;
        }
        if convert_section
            && !is_slide_flow
            && !attr.identifier.is_empty()
            && let Some((Block::Header(level, heading, title), content)) = children.split_first()
            // In other blocks, the heading need not be the only one.
            && (self.is_in_block && heading.identifier.is_empty()
                || Section::of_div(attr, children).is_some()
                    && (heading.identifier.is_empty()
                        || heading.identifier == attr.identifier))
        {
            let mut children = vec![Block::Header(
                *level,
                Attr {
                    identifier: attr.identifier.clone(),
                    ..heading.clone()
                },
                title.clone(),
            )];
            children.extend_from_slice(content);
            let attr = Attr {
                identifier: String::new(),
                ..attr.clone()
            };
            return self.div_content(&attr, &children);
        }
        if self.slides.is_none()
            && !self.is_in_block
            && Section::of_div(attr, children).is_some()
            && let Some((Block::Header(level, heading, title), content)) = children.split_first()
            && sets_language(heading)
        {
            // Both are one section, for which the attributes of the heading count
            // before those of the Div.
            let is_language = |name: &str| matches!(name, "lang" | "dir");
            let (own, rest): (Vec<_>, Vec<_>) =
                (heading.key_values.iter().cloned()).partition(|(name, _)| is_language(name));
            let mut attr = attr.clone();
            (attr.key_values).retain(|(name, _)| own.iter().all(|(own, _)| own != name));
            attr.key_values.extend(own);
            let heading = Attr {
                key_values: rest,
                ..heading.clone()
            };
            let mut children = vec![Block::Header(*level, heading, title.clone())];
            children.extend_from_slice(content);
            return self.div_content_with_section_conversion(&attr, &children, convert_section);
        }
        if attr.identifier == "refs" || has_class(attr, "csl-bib-body") {
            return self.reference_list(attr, children);
        }
        if attr.identifier.starts_with("ref-") {
            let content = self.blocks(children);
            return Doc::from(format!(
                "\\bibitem[\\citeproctext]{{{}}}",
                label(&attr.identifier)
            ))
            .above(content);
        }
        let is_slide_section = Section::of_div(attr, children).is_some();
        let has_slide_heading = self.slides.is_some_and(|slides| {
            children
                .iter()
                .any(|block| matches!(block, Block::Header(level, _, _) if *level <= slides.level))
        });
        let has_slide_body = self
            .slides
            .is_some_and(|slides| has_slide_body_after_heading(children, slides.level));
        let content = self.div_environments(attr, |engine| {
            if engine.is_in_frame && !is_slide_section && has_slide_heading && !has_slide_body {
                // Headings without a slide body stay ordinary sections, because
                // TeX stops at a frame inside the open one.
                engine.blocks(children)
            } else if is_slide_flow {
                engine.slide_body(children)
            } else if engine.slides.is_none() && !engine.is_in_block {
                engine.sections(children)
            } else {
                engine.blocks(children)
            }
        });
        phantom_label(&attr.identifier).above(content)
    }

    fn reference_list(&mut self, attr: &Attr, children: &[Block]) -> Doc {
        let content = self.blocks(children);
        self.reference_content(attr, content)
    }

    fn reference_content(&mut self, attr: &Attr, content: Doc) -> Doc {
        let target = phantom_label(&attr.identifier);
        if content.is_empty() {
            return target;
        }
        self.features.insert(Feature::References);
        let hanging = u8::from(has_class(attr, "hanging-indent"));
        let spacing = attribute(attr, "entry-spacing").unwrap_or("1");
        let spacing: String = spacing
            .chars()
            .filter(|ch| ch.is_ascii_digit() || *ch == '.')
            .collect();
        target.above(
            Doc::from(format!(
                "\\begin{{CSLReferences}}{{{hanging}}}{{{spacing}}}"
            ))
            .above(content)
            .above_blank("\\end{CSLReferences}"),
        )
    }

    pub fn heading(&mut self, level: i64, attr: &Attr, title: &[Inline]) -> Doc {
        self.line_has_text = false;
        let outer = std::mem::replace(&mut self.in_heading, true);
        let heading = self.heading_line(level, attr, title);
        self.in_heading = outer;
        heading
    }

    fn heading_line(&mut self, level: i64, attr: &Attr, title: &[Inline]) -> Doc {
        let mut title = self.ended_before_notes(title);
        if self.blanks_notes {
            blank_notes(title.to_mut());
        }
        let title = &*title;
        let division = self
            .options
            .top_level_division
            .unwrap_or(TopLevelDivision::Default);
        let depth = match division {
            // Beamer has parts but no chapters.
            TopLevelDivision::Part | TopLevelDivision::Chapter if self.slides.is_some() => {
                if level <= 1 { -1 } else { level - 1 }
            }
            _ => division.depth(level),
        };
        let command = match depth {
            ..=-1 => "part",
            0 => "chapter",
            1 => "section",
            2 => "subsection",
            3 => "subsubsection",
            4 => "paragraph",
            5 => "subparagraph",
            // LaTeX has no deeper division, so the title becomes a paragraph.
            _ => return self.inlines(title),
        };
        let unnumbered = has_class(attr, "unnumbered");
        let rendered = self.inlines(&protect_title(title));
        let plain = bookmark_text(title, self.text, self.options.markup.ascii);
        let listed = title_for_contents(title, false);

        let mut heading = Doc::from(format!("\\{command}"));
        if unnumbered {
            heading.push("*");
        } else if listed != title && !listed.is_empty() {
            // The contents and running heads must not repeat notes and images.
            heading.push(self.inlines(&listed).inside("[", "]"));
        }
        // PDF bookmarks cannot hold markup, so give them the plain title.
        // Laid out by itself, a title that ends in line feeds loses the last.
        if crate::layout::Doc::from(rendered.clone()).render(None) == plain {
            heading.push(braces(rendered));
        } else {
            heading.push(rendered.inside("{\\texorpdfstring{", format!("}}{{{plain}}}}}")));
        }
        if !attr.identifier.is_empty() {
            heading.push(format!("\\label{{{}}}", label(&attr.identifier)));
        }
        if unnumbered && !has_class(attr, "unlisted") {
            let listed = self.inlines(&title_for_contents(title, true));
            heading = heading
                .above(listed.inside(format!("\\addcontentsline{{toc}}{{{command}}}{{"), "}"));
        }
        if self.in_quote {
            Doc::from("\\mbox{}%").above(heading)
        } else {
            heading
        }
    }

    fn list(&mut self, numbering: Option<&ListAttributes>, items: &[Vec<Block>]) -> Doc {
        if items.is_empty() {
            return Doc::empty();
        }
        let environment = if numbering.is_some() {
            "enumerate"
        } else {
            "itemize"
        };
        let mut result = Doc::from(format!("\\begin{{{environment}}}"));
        if self.incremental() {
            result.push("[<+->]");
        }
        if let Some(attributes) = numbering {
            self.enumerate_depth += 1;
            let counter = format!(
                "enum{}",
                crate::writer::OrderedListCounter::new(ListAttributes {
                    start: self.enumerate_depth as i64,
                    style: ListNumberStyle::LowerRoman,
                    delimiter: ListNumberDelimiter::Period,
                })
                .next_marker()
                .trim_end_matches('.')
            );
            let is_default = attributes.style == ListNumberStyle::DefaultStyle
                && attributes.delimiter == ListNumberDelimiter::DefaultDelim;
            if !is_default {
                result = result.above(self.numbering(attributes, &counter));
            }
            if attributes.start != 1 {
                result = result.above(format!(
                    "\\setcounter{{{counter}}}{{{}}}",
                    attributes.start.saturating_sub(1)
                ));
            }
        }
        if items.iter().all(|item| is_tight(item)) {
            result = result.above("\\tightlist");
        }
        for item in items {
            let rendered = self.list_item(item, numbering.is_none());
            result = result.above(rendered);
        }
        if numbering.is_some() {
            self.enumerate_depth -= 1;
        }
        result.above(format!("\\end{{{environment}}}"))
    }

    fn numbering(&self, attributes: &ListAttributes, counter: &str) -> Doc {
        let (command, sample) = match attributes.style {
            ListNumberStyle::LowerRoman => ("roman", "i"),
            ListNumberStyle::UpperRoman => ("Roman", "I"),
            ListNumberStyle::LowerAlpha => ("alph", "a"),
            ListNumberStyle::UpperAlpha => ("Alph", "A"),
            ListNumberStyle::DefaultStyle | ListNumberStyle::Example | ListNumberStyle::Decimal => {
                ("arabic", "1")
            }
        };
        let (prefix, suffix) = match attributes.delimiter {
            ListNumberDelimiter::DefaultDelim | ListNumberDelimiter::Period => ("", "."),
            ListNumberDelimiter::OneParen => ("", ")"),
            ListNumberDelimiter::TwoParens => ("(", ")"),
        };
        if self.slides.is_some() {
            // Beamer takes a sample label instead of a label definition.
            if attributes.style == ListNumberStyle::Decimal
                && attributes.delimiter == ListNumberDelimiter::Period
            {
                return Doc::empty();
            }
            return format!("[{prefix}{sample}{suffix}]").into();
        }
        format!("\\def\\label{counter}{{{prefix}\\{command}{{{counter}}}{suffix}}}").into()
    }

    fn list_item(&mut self, item: &[Block], is_bullet: bool) -> Doc {
        let mut task = None;
        let mut content = item.to_vec();
        if is_bullet
            && let Some(Block::Plain(inlines) | Block::Para(inlines)) = content.first_mut()
            && let [Inline::Str(mark)] | [Inline::Str(mark), Inline::Space, ..] = inlines.as_slice()
        {
            task = match mark.as_str() {
                "\u{2610}" => Some("$\\square$"),
                "\u{2612}" => Some("$\\boxtimes$"),
                _ => None,
            };
            if task.is_some() {
                inlines.drain(..inlines.len().min(2));
            }
        }
        let mut start = Doc::from("\\item");
        if let Some(mark) = task {
            start.push(format!("[{mark}]"));
        }
        // A heading directly after the label would share its line.
        if matches!(item.first(), Some(Block::Header(..))) {
            start.push(" ~");
        }
        let content = self.blocks(&content);
        start.above(content.nest(2))
    }

    fn definition_list(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) -> Doc {
        if items.is_empty() {
            return Doc::empty();
        }
        let mut result = Doc::from("\\begin{description}");
        if self.incremental() {
            result.push("[<+->]");
        }
        if items
            .iter()
            .all(|(_, definitions)| definitions.iter().all(|blocks| is_tight(blocks)))
        {
            result = result.above("\\tightlist");
        }
        for (term, definitions) in items {
            let term = self.with_deferred_term(term);
            let mut content = Doc::empty();
            let mut follows_term = true;
            for definition in definitions {
                let rendered = if follows_term {
                    self.blocks_on_same_line(definition)
                } else {
                    self.blocks(definition)
                };
                follows_term &= definition.is_empty();
                content = content.above_blank(rendered);
            }
            let first = definitions.first().and_then(|blocks| blocks.first());
            let mut label = if Self::contains_unbraced_equals(&term.render(None)) {
                term.inside("\\item[{", "}]")
            } else {
                term.inside("\\item[", "]")
            };
            match first {
                Some(Block::Header(..) | Block::CodeBlock(..)) => label.push(" ~ "),
                Some(Block::BulletList(_) | Block::OrderedList(..)) => {
                    label = label.above("\\hfill");
                }
                _ => {}
            }
            result = result.above(label).above(content);
        }
        result.above("\\end{description}")
    }

    // Pandoc groups top-level equals signs inside `\item[...]` labels.
    fn contains_unbraced_equals(text: &str) -> bool {
        let mut depth = 0usize;
        let mut escaped = false;
        for ch in text.chars() {
            if escaped {
                escaped = false;
                continue;
            }
            match ch {
                '\\' => escaped = true,
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                '=' if depth == 0 => return true,
                _ => {}
            }
        }
        false
    }

    /// An item label: its notes are held back until after the list.
    fn with_deferred_term(&mut self, term: &[Inline]) -> Doc {
        let outer = std::mem::replace(&mut self.defer_notes, true);
        let outer_heading = std::mem::replace(&mut self.in_heading, true);
        let rendered = self.inlines(term);
        self.in_heading = outer_heading;
        self.defer_notes = outer;
        rendered
    }

    pub(super) fn caption(&mut self, caption: &Caption) -> (Doc, Doc) {
        let outer = std::mem::replace(&mut self.in_caption, true);
        let parts = self.caption_parts(caption);
        self.in_caption = outer;
        parts
    }

    fn caption_parts(&mut self, caption: &Caption) -> (Doc, Doc) {
        let long = crate::wiki::blocks_to_inlines(&caption.long);
        let long = self.ended_before_notes(&long);
        let text = self.inlines(&long);
        let short = match &caption.short {
            // Pandoc leaves the notes of a short caption out.
            Some(short) => {
                let listed = without_notes(&self.ended_before_notes(short));
                self.inlines(&listed).inside("[", "]")
            }
            None if contains_note(&long) => {
                let listed = without_notes(&long);
                self.inlines(&listed).inside("[", "]")
            }
            None => Doc::empty(),
        };
        (short, text)
    }

    fn figure(&mut self, attr: &Attr, caption: &Caption, content: &[Block]) -> Doc {
        let has_table = content.iter().any(contains_table);
        let is_subfigure = self.in_subfigure;
        // Also one alone in a figure or in a note there needs the package.
        if is_subfigure {
            self.features.insert(Feature::Subfigures);
        }
        let outer_defer = std::mem::replace(&mut self.defer_notes, true);
        let (short, text) = self.caption(caption);
        // Beamer prints a `\footnote` in the content of a figure. LaTeX prints
        // only its mark in a float and loses the text, so hold it back there.
        // A figure with a table does not float.
        self.defer_notes = outer_defer || self.slides.is_none() && !has_table;
        let outer = std::mem::replace(&mut self.in_subfigure, true);
        let body = if content.len() > 1 {
            self.side_by_side(content)
        } else {
            self.blocks_on_same_line(content)
        };
        self.in_subfigure = outer;
        self.defer_notes = outer_defer;
        // Long tables cannot float.
        if has_table {
            return Doc::cr().then(body);
        }
        if self.in_minipage {
            let ends_blank = text.is_empty() && !body.is_empty();
            let body = body.above_blank(text);
            let body = if ends_blank {
                body.then(Doc::blank())
            } else {
                body
            };
            return Doc::cr().then(environment("center", body));
        }
        let mut caption = text.inside(Doc::from("\\caption").then(short).then("{"), "}");
        if !attr.identifier.is_empty() {
            caption.push(format!("\\label{{{}}}", label(&attr.identifier)));
        }
        let above = self.options.markup.figure_caption_position == Some(CaptionPosition::Above);
        let body = if above {
            Doc::from("\\centering").above(caption).above(body)
        } else {
            Doc::from("\\centering").above(body).above(caption)
        };
        if is_subfigure {
            return body.then(Doc::cr());
        }
        let begin = match attribute(attr, "latex-placement") {
            Some(placement) => format!("\\begin{{figure}}[{placement}]"),
            None => "\\begin{figure}".to_owned(),
        };
        Doc::cr().then(Doc::from(begin).above(body).above("\\end{figure}"))
    }

    fn side_by_side(&mut self, content: &[Block]) -> Doc {
        // Parts share 90% of the line.
        let width = short_decimal(0.9 / content.len() as f64, 5);
        let mut parts = Vec::new();
        for block in content {
            let is_figure = matches!(block, Block::Figure(..));
            let name = if is_figure { "subfigure" } else { "minipage" };
            let body = self.block(block);
            parts.push(
                Doc::from(format!("\\begin{{{name}}}[t]{{{width}\\linewidth}}"))
                    .above(body.chomp_keeping_line_ends())
                    .above(format!("\\end{{{name}}}")),
            );
        }
        join(parts, &Doc::cr().then("\\hfill").then(Doc::cr()))
    }

    fn code_block(&mut self, attr: &Attr, text: &str) -> Doc {
        let target = if attr.identifier.is_empty() {
            Doc::empty()
        } else {
            phantom_label(&attr.identifier).then("%")
        };
        if self.options.has_extension("literate_haskell", false)
            && has_class(attr, "haskell")
            && has_class(attr, "literate")
        {
            self.features.insert(Feature::LiterateCode);
            let body = Doc::from("\\begin{code}")
                .above(Doc::text(text))
                .above("\\end{code}");
            return target.above(body).flush().then(Doc::cr());
        }
        if self.options.syntax_highlighting == SyntaxHighlighting::Idiomatic {
            // The first line end is not one that a template merges with its own.
            return listing(attr, text).then(Doc::cr()).flush().then(Doc::cr());
        }
        let ends_verbatim = text.contains("\\end{verbatim}") || text.contains("\\end{Verbatim}");
        let highlights = self.options.syntax_highlighting != SyntaxHighlighting::None;
        let definitions = &self.options.syntax_definition;
        let has_fault = highlights
            && crate::highlight::definition_fault(definitions, &attr.classes, text).is_some();
        // Code that ends a plain environment needs the other one all the same.
        let is_marked = highlights && !attr.classes.is_empty() && !has_fault;
        if !(ends_verbatim || is_marked) {
            let name = if self.in_note {
                self.features.insert(Feature::VerbatimInNote);
                "Verbatim"
            } else {
                "verbatim"
            };
            let mut body = Doc::from(format!("\\begin{{{name}}}")).then(Doc::cr());
            body.push(Doc::text(text));
            body.push(Doc::cr());
            body.push(format!("\\end{{{name}}}"));
            return target.above(body).flush().then(Doc::cr());
        }
        let tokens = if highlights {
            self.tokens(attr, text)
        } else {
            None
        };
        if highlights {
            self.features.insert(Feature::Highlighting);
        }
        if self.in_note {
            self.features.insert(Feature::VerbatimInNote);
        }
        let lines = token_lines(tokens, text);
        let mut environment = String::new();
        if has_class(attr, "numberLines") || has_class(attr, "number-lines") {
            environment.push_str("numbers=left,");
            environment.push(',');
            let start = crate::highlight::start_line(attr);
            if start != 1 {
                environment.push_str(&format!("firstnumber={start},"));
            }
        }
        let mut body = format!("\\begin{{Shaded}}\n\\begin{{Highlighting}}[{environment}]\n");
        for line in lines {
            for token in line {
                push_token(&token, false, &mut body);
            }
            body.push('\n');
        }
        // The line end belongs to the code, so a template adds its own after it.
        body.push_str("\\end{Highlighting}\n\\end{Shaded}\n");
        target.above(Doc::text(&body)).flush().then(Doc::cr())
    }

    fn tokens(&mut self, attr: &Attr, text: &str) -> Option<Vec<Token>> {
        if has_class(attr, "nohighlight") || has_class(attr, "no-highlight") {
            return None;
        }
        crate::highlight::tokenize_classes(&self.options.syntax_definition, &attr.classes, text)
    }

    /// The inlines with the commands that cannot hold a note of several
    /// paragraphs ended before it, for text that is also written without its
    /// notes. Beamer keeps such a note in the command.
    fn ended_before_notes<'b>(&self, inlines: &'b [Inline]) -> Cow<'b, [Inline]> {
        if self.slides.is_some() || !contains(inlines, &is_long_note) {
            return Cow::Borrowed(inlines);
        }
        let mut result = Vec::new();
        for inline in inlines {
            for mut part in split_at_long_notes(inline) {
                if let Some(children) = children_of_mut(&mut part) {
                    *children = self.ended_before_notes(children).into_owned();
                }
                result.push(part);
            }
        }
        Cow::Owned(result)
    }

    pub fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        let split: Vec<Inline>;
        let inlines = if self.slides.is_none() && inlines.iter().any(must_end_before_note) {
            split = inlines.iter().flat_map(split_at_long_notes).collect();
            &split
        } else {
            inlines
        };
        let mut result = Doc::empty();
        let mut leading = true;
        for (index, inline) in inlines.iter().enumerate() {
            match inline {
                Inline::LineBreak => {
                    if leading && index == 0 || leading && inlines[index - 1] == Inline::LineBreak {
                        result.push("\\hfill\\break");
                        result.push(Doc::cr());
                        self.line_has_text = true;
                    } else {
                        // A line of nothing but verbatim boxes would lose its height.
                        if !self.line_has_text {
                            result.push("\\strut ");
                        }
                        result.push("\\\\");
                        result.push(Doc::cr());
                        self.line_has_text = false;
                    }
                    continue;
                }
                Inline::Str(text)
                    if !leading
                        && inlines[index - 1] == Inline::LineBreak
                        && text.starts_with('\u{a0}') =>
                {
                    result.push("\\strut ");
                }
                _ => {}
            }
            let shows_nothing = match inline {
                Inline::Space | Inline::SoftBreak => true,
                Inline::Span(_, children) => children.is_empty(),
                Inline::Note(_) => self.blanks_notes,
                _ => false,
            };
            if !shows_nothing {
                self.line_has_text |= self.writes_text(inline);
            }
            leading = false;
            let rendered = self.inline(inline);
            let is_quoted = matches!(inline, Inline::Quoted(..));
            let thin_space_before =
                is_quoted && index > 0 && Self::quote_edge(&inlines[index - 1], false);
            let thin_space_after = is_quoted
                && inlines
                    .get(index + 1)
                    .is_some_and(|next| Self::quote_edge(next, true));
            // Pandoc separates a text quote adjacent to an inline quote with a thin space.
            if thin_space_before {
                result.push("\\,");
            }
            result.push(rendered);
            if thin_space_after {
                result.push("\\,");
            }
        }
        result
    }

    /// Whether the inline itself puts text on the line. Those that hold others
    /// leave it to them.
    fn writes_text(&self, inline: &Inline) -> bool {
        match inline {
            Inline::Str(_) | Inline::Math(..) | Inline::Note(_) => true,
            Inline::RawInline(format, _) => self.writes_raw(format),
            Inline::Image(_, _, target) => !target.url.starts_with("data:"),
            _ => false,
        }
    }

    fn writes_raw(&self, format: &str) -> bool {
        is_tex(format) || self.slides.is_some() && format.eq_ignore_ascii_case("beamer")
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(text) => {
                if text.contains('\u{200c}') {
                    self.features.insert(Feature::ZeroWidthNonJoiner);
                }
                Doc::text(&if self.options.markup.ascii {
                    escape::escape_to_ascii(text, self.text)
                } else {
                    escape::escape(text, self.text)
                })
            }
            Inline::Space => Doc::space(),
            Inline::SoftBreak => match self.options.wrap {
                WrapMode::Preserve => Doc::cr(),
                WrapMode::Auto | WrapMode::None => Doc::space(),
            },
            Inline::LineBreak => Doc::from("\\\\").then(Doc::cr()),
            Inline::Emph(children) => command("emph", self.inlines(children)),
            Inline::Strong(children) => command("textbf", self.inlines(children)),
            Inline::Underline(children) => self.soul("ul", children),
            Inline::Strikeout(children) => self.soul("st", children),
            Inline::SmallCaps(children) => command("textsc", self.inlines(children)),
            Inline::Superscript(children) => command("textsuperscript", self.inlines(children)),
            Inline::Subscript(children) => command("textsubscript", self.inlines(children)),
            Inline::Quoted(kind, children) => self.quoted(*kind, children),
            Inline::Cite(citations, children) => match self.options.cite_method {
                Some(method) => self.citation(method, citations),
                None => {
                    let outer = std::mem::replace(&mut self.in_citation, true);
                    let content = self.inlines(children);
                    self.in_citation = outer;
                    content
                }
            },
            Inline::Code(attr, text) => {
                let code = self.inline_code(attr, text);
                if self.in_soul {
                    command("mbox", code)
                } else if self.in_caption {
                    Doc::from("\\protect").then(code)
                } else {
                    code
                }
            }
            Inline::Math(kind, text) if !self.uses(Feature::Cancel) && cancels(text) => {
                self.features.insert(Feature::Cancel);
                self.inline(&Inline::Math(*kind, text.clone()))
            }
            Inline::Math(MathType::DisplayMath, text) if is_display_environment(text) => {
                Doc::text(text)
            }
            Inline::Math(MathType::DisplayMath, text) if self.in_soul => {
                Doc::text(&format!("$${}$$", math_source(text)))
            }
            Inline::Math(MathType::DisplayMath, text) if self.in_table_cell => {
                Doc::text(&format!("\\({}\\)", math_source(text)))
            }
            Inline::Math(MathType::DisplayMath, text) => {
                Doc::text(&format!("\\[{}\\]", math_source(text)))
            }
            Inline::Math(MathType::InlineMath, text) if starts_display(text) => {
                Doc::text(&math_source(text))
            }
            Inline::Math(MathType::InlineMath, text) if self.in_soul => {
                Doc::text(&format!("${}$", math_source(text)))
            }
            Inline::Math(MathType::InlineMath, text) => {
                Doc::text(&format!("\\({}\\)", math_source(text)))
            }
            Inline::RawInline(format, text) => {
                if self.writes_raw(format) {
                    Doc::text(text)
                } else {
                    Doc::empty()
                }
            }
            Inline::Link(attr, children, target) => {
                let link = self.link(children, &target.url);
                let link = if self.in_soul && !target.url.starts_with('#') {
                    command("mbox", link)
                } else {
                    link
                };
                phantom_label(&attr.identifier).then(link)
            }
            Inline::Image(_, _, target) if target.url.starts_with("data:") => Doc::empty(),
            Inline::Image(attr, alt, target) => {
                self.features.insert(Feature::Graphics);
                let has_alt = attribute(attr, "alt").is_some() || !alt.is_empty();
                let description = match attribute(attr, "alt") {
                    Some(description) => description.to_owned(),
                    None => crate::layout::blocks::stringify(alt),
                };
                let alt = breakable(&words(&description), self.text, self.options.markup.ascii);
                image(attr, alt, &target.url, has_alt)
            }
            Inline::Note(_) if self.blanks_notes => braces(Doc::empty()),
            Inline::Note(content) => self.note(content),
            Inline::Span(attr, children) => self.span(attr, children),
        }
    }

    fn soul(&mut self, name: &str, children: &[Inline]) -> Doc {
        self.features.insert(Feature::Strikeout);
        let outer = std::mem::replace(&mut self.in_soul, true);
        let content = self.inlines(children);
        self.in_soul = outer;
        command(name, content)
    }

    fn quote_edge(inline: &Inline, at_start: bool) -> bool {
        let Inline::Str(text) = inline else {
            return false;
        };
        let quote = if at_start {
            text.chars().next()
        } else {
            text.chars().next_back()
        };
        quote.is_some_and(escape::is_curly_quote)
    }

    fn quoted(&mut self, kind: QuoteType, children: &[Inline]) -> Doc {
        let (open, close) = quotation_marks(kind, self.text);
        let content = self.inlines(children);
        let text = content.render(None);
        let mut result = Doc::from(open);
        if matches!(children.first(), Some(Inline::Quoted(..))) && text.starts_with(['`', '‘', '“'])
        {
            result.push("\\,");
        }
        result.push(content);
        if matches!(children.last(), Some(Inline::Quoted(..))) && text.ends_with(['\'', '’', '”'])
        {
            result.push("\\,");
        }
        result.then(close)
    }

    fn inline_code(&mut self, attr: &Attr, text: &str) -> Doc {
        let plain = || {
            Doc::text(&format!(
                "\\texttt{{{}}}",
                escape::escape(text, Context::Code)
            ))
        };
        if self.in_heading {
            return plain();
        }
        if self.options.syntax_highlighting == SyntaxHighlighting::Idiomatic {
            if self.in_note {
                self.features.insert(Feature::VerbatimInNote);
            }
            let mut options = String::new();
            if let Some(language) = attr
                .classes
                .iter()
                .find_map(|class| listings_language(class))
            {
                options = format!("[language={language}]");
            }
            let delimiter = "!\"'()*,-./:;?@"
                .chars()
                .find(|ch| !text.contains(*ch))
                .unwrap_or('!');
            let escaped: String = text
                .chars()
                .flat_map(|ch| {
                    let escape = matches!(ch, '\\' | '{' | '}' | '%' | '~' | '_' | '&' | '#' | '^');
                    escape.then_some('\\').into_iter().chain([ch])
                })
                .collect();
            return Doc::text(&format!(
                "\\passthrough{{\\lstinline{options}{delimiter}{escaped}{delimiter}}}"
            ));
        }
        if self.options.syntax_highlighting == SyntaxHighlighting::None || text.is_empty() {
            return plain();
        }
        let is_known = attr
            .classes
            .iter()
            .any(|class| crate::highlight::highlighter_language(class).is_some());
        let numbered = has_class(attr, "numberLines") || has_class(attr, "number-lines");
        if !(is_known || numbered || !self.options.syntax_definition.is_empty()) {
            return plain();
        }
        let tokens = self.tokens(attr, text);
        if tokens.is_none() && !numbered && !is_known {
            return plain();
        }
        self.features.insert(Feature::Highlighting);
        let mut body = String::from("\\VERB|");
        for (index, line) in token_lines(tokens, text).into_iter().enumerate() {
            if index > 0 {
                body.push('\n');
            }
            for token in line {
                push_token(&token, true, &mut body);
            }
        }
        body.push('|');
        Doc::text(&body)
    }

    fn link(&mut self, children: &[Inline], target: &str) -> Doc {
        if let Some(identifier) = target.strip_prefix('#') {
            let content = self.inlines(children);
            let identifier = escape::label(identifier);
            if self.in_citation && identifier.starts_with("ref-") {
                return content.inside(format!("\\citeproc{{{identifier}}}{{"), "}");
            }
            return if self.slides.is_some() {
                content.inside(format!("\\hyperlink{{{identifier}}}{{"), "}")
            } else {
                content.inside(format!("\\hyperref[{identifier}]{{"), "}")
            };
        }
        if let [Inline::Str(text)] = children {
            if text.is_ascii() && escape::is_same_address(text, target) {
                return format!("\\url{{{}}}", escape::url(target)).into();
            }
            if target
                .strip_prefix("mailto:")
                .is_some_and(|address| escape::is_same_address(text, address))
            {
                self.line_has_text = true;
                return format!(
                    "\\href{{{}}}{{\\nolinkurl{{{}}}}}",
                    escape::url(target),
                    escape::escape(text, Context::Text)
                )
                .into();
            }
        }
        self.inlines(children)
            .inside(format!("\\href{{{}}}{{", escape::url(target)), "}")
    }

    fn note(&mut self, content: &[Block]) -> Doc {
        let outer_note = std::mem::replace(&mut self.in_note, true);
        let outer_quote = std::mem::replace(&mut self.in_quote, false);
        let outer_minipage = self.in_minipage;
        let defer_this_note = self.defer_notes || outer_note;
        // The text below the figure is outside of its float, where `\caption`
        // does not work.
        self.in_minipage |= self.in_subfigure && defer_this_note;
        let held = std::mem::take(&mut self.deferred_notes);
        let body = self.blocks(content).chomp_nested_blank();
        let nested = std::mem::take(&mut self.deferred_notes);
        self.deferred_notes = held;
        self.in_minipage = outer_minipage;
        self.in_quote = outer_quote;
        self.in_note = outer_note;
        let mut body = body.nest(2);
        // Nothing may follow the end of a verbatim environment on its line.
        if matches!(content.last(), Some(Block::CodeBlock(..))) {
            body.push(Doc::cr());
        }
        if defer_this_note {
            self.features.insert(Feature::DeferredNotes);
            self.note_marks += 1;
            let mark = self.note_marks;
            self.deferred_notes
                .push(body.inside(format!("\\pandocfootnotetext{{{mark}}}{{"), "}"));
            self.deferred_notes.extend(nested);
            return format!("\\pandocfootnotemark{{{mark}}}").into();
        }
        let open = if self.incremental() {
            "\\footnote<.->[frame]{"
        } else if self.slides.is_some() {
            "\\footnote<\\value{beamerpauses}->[frame]{"
        } else {
            "\\footnote{"
        };
        let footnote = body.inside(open, "}");
        self.deferred_notes.extend(nested);
        footnote
    }

    fn span(&mut self, attr: &Attr, children: &[Inline]) -> Doc {
        let mut commands: Vec<String> = Vec::new();
        let mut line_end = Doc::default();
        for class in &attr.classes {
            let name = match class.as_str() {
                "csl-block" => "CSLBlock",
                "csl-left-margin" => "CSLLeftMargin",
                "csl-right-inline" => "CSLRightInline",
                "csl-indent" => "CSLIndent",
                "csl-no-emph" => "textup",
                "csl-no-strong" => "textnormal",
                "csl-no-smallcaps" => "textnormal",
                _ => continue,
            };
            commands.push(name.into());
            if name.starts_with("CSL") && line_end.is_empty() {
                line_end = Doc::cr();
            }
        }
        // The text goes on beside what is before it, so its line end is no space.
        if has_class(attr, "csl-right-inline") {
            line_end = Doc::text("%").then(Doc::cr());
        }
        match attribute(attr, "dir") {
            Some("rtl") => commands.push("RL".into()),
            Some("ltr") => commands.push("LR".into()),
            _ => {}
        }
        if let Some(language) = babel_language(attr) {
            commands.push(format!("foreignlanguage{{{language}}}"));
        }
        // Pandoc marks only what has no other attribute.
        let is_marked = attr.identifier.is_empty()
            && attr.key_values.is_empty()
            && matches!(attr.classes.as_slice(), [class] if class == "mark");
        let content = if is_marked {
            commands.push("hl".into());
            self.features.insert(Feature::Strikeout);
            let outer = std::mem::replace(&mut self.in_soul, true);
            let content = self.inlines(children);
            self.in_soul = outer;
            content
        } else {
            self.inlines(children)
        };
        let content = if commands.is_empty() {
            braces(content)
        } else {
            commands
                .iter()
                .rev()
                .fold(content, |content, name| command(name, content))
        };
        line_end.then(phantom_label(&attr.identifier)).then(content)
    }
}

/// Whether the formula brings its own display environment.
fn is_display_environment(text: &str) -> bool {
    text.trim_start()
        .strip_prefix("\\begin{")
        .and_then(|rest| rest.split_once('}'))
        .is_some_and(|(name, _)| {
            matches!(name, "displaymath" | "eqnarray" | "subequations")
                || matches!(
                    name.strip_suffix('*').unwrap_or(name),
                    "align"
                        | "alignat"
                        | "darray"
                        | "dgroup"
                        | "dmath"
                        | "equation"
                        | "flalign"
                        | "gather"
                        | "multline"
                )
        })
}

/// Whether the items of this shape are set without extra space: they start
/// with plain text, or with a list that does. A definition list does not make
/// its containing list tight, even when its own definitions do.
fn is_tight(item: &[Block]) -> bool {
    match item {
        [] | [Block::Plain(_), ..] => true,
        [Block::BulletList(items)] | [Block::OrderedList(_, items)] => {
            items.iter().all(|item| is_tight(item))
        }
        _ => false,
    }
}

fn contains_table(block: &Block) -> bool {
    match block {
        Block::Table(_) => true,
        Block::Div(_, children) | Block::BlockQuote(children) | Block::Figure(_, _, children) => {
            children.iter().any(contains_table)
        }
        _ => false,
    }
}

/// The words of `text` with one space between them, as Haskell's `words` parts
/// them: no-break spaces and line separators belong to a word.
fn words(text: &str) -> String {
    text.split(|ch: char| {
        ch.is_whitespace() && !matches!(ch, '\u{85}' | '\u{a0}' | '\u{2028}' | '\u{2029}')
    })
    .filter(|word| !word.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}
fn children_of(inline: &Inline) -> Option<&Vec<Inline>> {
    match inline {
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Quoted(_, children)
        | Inline::Span(_, children)
        | Inline::Link(_, children, _)
        | Inline::Cite(_, children) => Some(children),
        _ => None,
    }
}

pub(super) fn children_of_mut(inline: &mut Inline) -> Option<&mut Vec<Inline>> {
    match inline {
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Quoted(_, children)
        | Inline::Span(_, children)
        | Inline::Link(_, children, _)
        | Inline::Cite(_, children) => Some(children),
        _ => None,
    }
}

/// Whether the inline is a note of anything but one paragraph.
fn is_long_note(inline: &Inline) -> bool {
    matches!(inline, Inline::Note(content)
        if !matches!(content.as_slice(), [Block::Plain(_) | Block::Para(_)]))
}

/// The content of a command whose argument TeX does not allow to hold a
/// paragraph end, and that Pandoc therefore ends before a long note. It does
/// not do so for other commands.
fn content_split_at_notes(inline: &Inline) -> Option<&[Inline]> {
    match inline {
        Inline::Emph(children)
        | Inline::Strong(children)
        | Inline::Underline(children)
        | Inline::Strikeout(children) => Some(children),
        _ => None,
    }
}

/// Whether a long note stands in the command, maybe within others of the kind.
fn must_end_before_note(inline: &Inline) -> bool {
    content_split_at_notes(inline).is_some_and(|children| {
        children
            .iter()
            .any(|child| is_long_note(child) || must_end_before_note(child))
    })
}

/// The command in parts, with its long notes between them. A part may be empty.
fn split_at_long_notes(inline: &Inline) -> Vec<Inline> {
    if !must_end_before_note(inline) {
        return vec![inline.clone()];
    }
    let part = |content: Vec<Inline>| {
        let mut part = inline.clone();
        if let Some(children) = children_of_mut(&mut part) {
            *children = content;
        }
        part
    };
    let mut result = Vec::new();
    let mut content = Vec::new();
    let children = content_split_at_notes(inline).unwrap_or_default();
    for child in children.iter().flat_map(split_at_long_notes) {
        if is_long_note(&child) {
            result.push(part(std::mem::take(&mut content)));
            result.push(child);
        } else {
            content.push(child);
        }
    }
    result.push(part(content));
    result
}

fn contains_note(inlines: &[Inline]) -> bool {
    contains(inlines, &|inline| matches!(inline, Inline::Note(_)))
}

fn contains(inlines: &[Inline], wanted: &impl Fn(&Inline) -> bool) -> bool {
    inlines.iter().any(|inline| {
        wanted(inline) || children_of(inline).is_some_and(|children| contains(children, wanted))
    })
}

/// Text without markup, but with its quotation marks.
pub(crate) fn without_notes(inlines: &[Inline]) -> Vec<Inline> {
    let mut result = Vec::new();
    for inline in inlines {
        if matches!(inline, Inline::Note(_)) {
            continue;
        }
        let mut inline = inline.clone();
        if let Some(children) = children_of_mut(&mut inline) {
            *children = without_notes(children);
        }
        result.push(inline);
    }
    result
}

/// Put an empty group in the place of each note.
fn blank_notes(inlines: &mut [Inline]) {
    for inline in inlines {
        if matches!(inline, Inline::Note(_)) {
            *inline = Inline::Span(Attr::empty(), Vec::new());
        } else if let Some(children) = children_of_mut(inline) {
            blank_notes(children);
        }
    }
}

/// A title without notes, images and link targets for the table of contents
/// and, for `\addcontentsline`, with links reduced to a group.
fn title_for_contents(title: &[Inline], unlink: bool) -> Vec<Inline> {
    let mut result = Vec::new();
    for inline in title {
        match inline {
            Inline::Span(attr, _) if !attr.identifier.is_empty() => continue,
            _ if contains(std::slice::from_ref(inline), &|inline| {
                matches!(inline, Inline::Note(_) | Inline::Image(..))
            }) =>
            {
                continue;
            }
            Inline::Link(_, children, _) if unlink => {
                result.push(Inline::Span(
                    Attr::empty(),
                    title_for_contents(children, unlink),
                ));
                continue;
            }
            _ => {}
        }
        let mut inline = inline.clone();
        if let Some(children) = children_of_mut(&mut inline) {
            *children = title_for_contents(children, unlink);
        }
        result.push(inline);
    }
    result
}

/// Guard the commands that would expand too early inside a heading.
fn protect_title(title: &[Inline]) -> Vec<Inline> {
    let raw = |text: String| Inline::RawInline("latex".into(), text);
    let mut result = Vec::new();
    for inline in title {
        let mut inline = inline.clone();
        if let Some(children) = children_of_mut(&mut inline) {
            *children = protect_title(children);
        }
        match inline {
            Inline::Image(..) => {
                result.push(raw("\\protect".into()));
                result.push(inline);
            }
            Inline::Span(mut attr, children) if !attr.identifier.is_empty() => {
                result.push(raw(format!(
                    "\\protect\\hypertarget{{{}}}{{}}",
                    label(&attr.identifier)
                )));
                attr.identifier.clear();
                result.push(Inline::Span(attr, children));
            }
            _ => result.push(inline),
        }
    }
    result
}

/// Title text for a PDF bookmark: no markup, but with LaTeX quotation marks.
fn quotation_marks(kind: QuoteType, context: Context) -> (&'static str, &'static str) {
    match (kind, context) {
        (QuoteType::DoubleQuote, Context::Text) => ("``", "''"),
        (QuoteType::SingleQuote, Context::Text) => ("`", "'"),
        (kind, _) => crate::plain::quotation_marks(kind),
    }
}

fn bookmark_text(inlines: &[Inline], context: Context, ascii: bool) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Quoted(kind, children) => {
                let (open, close) = quotation_marks(*kind, context);
                out.push_str(open);
                out.push_str(&bookmark_text(children, context, ascii));
                out.push_str(close);
            }
            Inline::Image(_, children, _) => out.push_str(&bookmark_text(children, context, ascii)),
            Inline::RawInline(..) => {}
            other => match children_of(other) {
                Some(children) => out.push_str(&bookmark_text(children, context, ascii)),
                None => {
                    // Line feeds inside of text stay, unlike breaks between words.
                    let text = match other {
                        Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                            text.clone()
                        }
                        _ => crate::passes::plain_text(std::slice::from_ref(other)),
                    };
                    out.push_str(&if ascii {
                        escape::escape_to_ascii(&text, context)
                    } else {
                        escape::escape(&text, context)
                    });
                }
            },
        }
    }
    out
}

fn columns(attr: &Attr, content: Doc) -> Doc {
    let mut options = vec![column_alignment(attr).unwrap_or("T").to_owned()];
    if let Some(width) = attribute(attr, "totalwidth") {
        options.push(format!("totalwidth={}", dimension_or_raw(width)));
    }
    if has_class(attr, "onlytextwidth") {
        options.push("onlytextwidth".into());
    }
    Doc::from(format!("\\begin{{columns}}[{}]", options.join(",")))
        .above(content.chomp_keeping_line_ends())
        .above("\\end{columns}")
}

pub(crate) fn column(attr: &Attr, content: Doc) -> Doc {
    let width = attribute(attr, "width")
        .and_then(|value| dimension(value, "linewidth"))
        .unwrap_or_else(|| "0.48\\linewidth".into());
    let align = column_alignment(attr)
        .map(|align| format!("[{align}]"))
        .unwrap_or_default();
    Doc::from(format!("\\begin{{column}}{align}{{{width}}}"))
        .above(content.chomp_keeping_line_ends())
        .above("\\end{column}")
}

fn column_alignment(attr: &Attr) -> Option<&'static str> {
    match attribute(attr, "align")? {
        "top" => Some("T"),
        "top-baseline" => Some("t"),
        "bottom" => Some("b"),
        "center" => Some("c"),
        _ => None,
    }
}

/// `value` rounded to `digits` decimals, without trailing zeros.
pub(crate) fn short_decimal(value: f64, digits: usize) -> String {
    let fixed = format!("{value:.digits$}");
    if !fixed.contains('.') {
        return fixed;
    }
    let short = fixed.trim_end_matches('0').trim_end_matches('.');
    short.to_owned()
}

fn dimension_or_raw(value: &str) -> String {
    dimension(value, "linewidth").unwrap_or_default()
}

/// A LaTeX length, or `None` when the unit is unknown.
fn dimension(value: &str, relative_to: &str) -> Option<String> {
    let split = value
        .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(split);
    let number: f64 = number.parse().ok()?;
    if !number.is_finite() || number > 1_000_000.0 {
        return None;
    }
    match unit.trim() {
        "%" => Some(format!(
            "{}\\{relative_to}",
            short_decimal(number / 100.0, 5)
        )),
        "" | "px" => Some(format!("{}in", short_decimal(number.trunc() / 96.0, 5))),
        unit @ ("in" | "cm" | "mm" | "pt" | "pc" | "em") => {
            Some(format!("{}{unit}", short_decimal(number, 5)))
        }
        "inch" => Some(format!("{}in", short_decimal(number, 5))),
        _ => None,
    }
}

pub(crate) fn is_svg(target: &str) -> bool {
    target.to_ascii_lowercase().ends_with(".svg")
}

fn cancels(math: &str) -> bool {
    ["\\cancel{", "\\bcancel{", "\\xcancel{"]
        .iter()
        .any(|command| math.contains(command))
}

fn image(attr: &Attr, alt: Doc, target: &str, has_alt: bool) -> Doc {
    let width = attribute(attr, "width").and_then(|value| dimension(value, "linewidth"));
    let height = attribute(attr, "height").and_then(|value| dimension(value, "textheight"));
    let bounded = width.is_none() && height.is_none();
    let is_svg = is_svg(target);
    let mut options: Vec<Doc> = Vec::new();
    match (&width, &height) {
        (None, None) => options.push("keepaspectratio".into()),
        (Some(width), Some(height)) => {
            options.push(format!("width={width}").into());
            options.push(format!("height={height}").into());
        }
        (Some(width), None) => {
            options.push(format!("width={width}").into());
            options.push("height=\\textheight".into());
            options.push("keepaspectratio".into());
        }
        (None, Some(height)) => {
            options.push("width=\\linewidth".into());
            options.push(format!("height={height}").into());
            options.push("keepaspectratio".into());
        }
    }
    for name in ["page", "trim", "clip"] {
        if let Some(value) = attribute(attr, name)
            && value
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || " .-".contains(ch))
        {
            options.push(format!("{name}={value}").into());
        }
    }
    if has_alt && !is_svg {
        options.push(if alt.is_empty() {
            "alt={}".into()
        } else {
            alt.inside("alt={", "}")
        });
    }
    let name = if is_svg {
        "\\includesvg"
    } else {
        "\\includegraphics"
    };
    let graphic = join(options, &",".into())
        .inside(format!("{name}["), "]")
        .then(format!("{{{}}}", escape::image_source(target)));
    if bounded {
        command("pandocbounded", graphic)
    } else {
        graphic
    }
}

/// Generated by asking the reference for each language it knows.
fn listings_language(class: &str) -> Option<&'static str> {
    Some(match class.to_ascii_lowercase().as_str() {
        "abap" => "ABAP",
        "acm" => "ACM",
        "acsl" => "ACSL",
        "ada" => "Ada",
        "algol" => "Algol",
        "ant" => "Ant",
        "assembler" => "Assembler",
        "awk" => "Awk",
        "bash" => "bash",
        "c" | "cs" => "C",
        "c++" | "cpp" => "{C++}",
        "cil" => "CIL",
        "clean" => "Clean",
        "cobol" => "Cobol",
        "comsol" => "Comsol",
        "csh" => "csh",
        "delphi" => "Delphi",
        "eiffel" => "Eiffel",
        "elan" => "Elan",
        "elisp" => "elisp",
        "erlang" => "erlang",
        "euphoria" => "Euphoria",
        "fortran" => "Fortran",
        "gap" => "GAP",
        "gcl" => "GCL",
        "gnuplot" => "Gnuplot",
        "go" => "Go",
        "hansl" => "hansl",
        "haskell" => "Haskell",
        "html" => "HTML",
        "idl" => "IDL",
        "inform" => "inform",
        "java" => "Java",
        "jvmis" => "JVMIS",
        "ksh" => "ksh",
        "latex" | "tex" => "TeX",
        "lingo" => "Lingo",
        "lisp" => "Lisp",
        "llvm" => "LLVM",
        "logo" => "Logo",
        "lua" => "Lua",
        "make" | "makefile" => "make",
        "mathematica" => "Mathematica",
        "matlab" => "Matlab",
        "mercury" => "Mercury",
        "metapost" => "MetaPost",
        "miranda" => "Miranda",
        "mizar" => "Mizar",
        "ml" => "ML",
        "monobasic" | "purebasic" => "Basic",
        "mupad" => "MuPAD",
        "nastran" => "NASTRAN",
        "ocl" => "OCL",
        "octave" => "Octave",
        "oorexx" => "OORexx",
        "oz" => "Oz",
        "pascal" => "Pascal",
        "perl" => "Perl",
        "php" => "PHP",
        "plasm" => "Plasm",
        "postscript" => "PostScript",
        "pov" => "POV",
        "prolog" => "Prolog",
        "promela" => "Promela",
        "pstricks" => "PSTricks",
        "python" => "Python",
        "r" => "R",
        "reduce" => "Reduce",
        "rexx" => "Rexx",
        "rsl" => "RSL",
        "ruby" => "Ruby",
        "s" => "S",
        "sas" => "SAS",
        "scala" => "Scala",
        "scilab" => "Scilab",
        "sh" => "sh",
        "shelxl" => "SHELXL",
        "simula" => "Simula",
        "sparql" => "SPARQL",
        "sql" => "SQL",
        "swift" => "Swift",
        "tcl" => "tcl",
        "vbscript" => "VBScript",
        "verilog" => "Verilog",
        "vhdl" => "VHDL",
        "vrml" => "VRML",
        "xml" => "XML",
        "xslt" => "XSLT",
        _ => return None,
    })
}

fn listing(attr: &Attr, text: &str) -> Doc {
    let mut options = Vec::new();
    if let Some(language) = attr
        .classes
        .iter()
        .find_map(|class| listings_language(class))
    {
        options.push(format!("language={language}"));
    }
    if has_class(attr, "numberLines") || has_class(attr, "number-lines") {
        options.push("numbers=left".into());
    }
    for (key, value) in &attr.key_values {
        let escaped = escape::escape(value, Context::Text);
        let value = if value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ".-".contains(ch))
        {
            escaped
        } else {
            format!("{{{escaped}}}")
        };
        match key.as_str() {
            "startFrom" => options.push(format!("firstnumber={value}")),
            _ if key.chars().all(|ch| ch.is_ascii_alphanumeric()) => {
                options.push(format!("{key}={value}"));
            }
            _ => {}
        }
    }
    if !attr.identifier.is_empty() {
        options.push(format!("label={}", label(&attr.identifier)));
    }
    let options = if options.is_empty() {
        String::new()
    } else {
        format!("[{}]", options.join(", "))
    };
    // The body is not escaped, so it must not end its own environment.
    let text = text.replace("\\end{lstlisting}", "\\end {lstlisting}");
    Doc::from(format!("\\begin{{lstlisting}}{options}"))
        .then(Doc::cr())
        .then(Doc::text(&text))
        .then(Doc::cr())
        .then("\\end{lstlisting}")
}

/// Split tokens at line ends; without tokens every line is one normal token.
pub(crate) fn token_lines(tokens: Option<Vec<Token>>, text: &str) -> Vec<Vec<Token>> {
    let text = text.strip_suffix('\n').unwrap_or(text);
    let Some(tokens) = tokens else {
        return text
            .split('\n')
            .map(|line| {
                if line.is_empty() {
                    Vec::new()
                } else {
                    vec![Token {
                        kind: TokenKind::Normal,
                        text: line.to_owned(),
                    }]
                }
            })
            .collect();
    };
    let mut lines = vec![Vec::new()];
    for token in tokens {
        for (index, piece) in token.text.split('\n').enumerate() {
            if index > 0 {
                lines.push(Vec::new());
            }
            if !piece.is_empty() {
                lines.last_mut().expect("starts with a line").push(Token {
                    kind: token.kind,
                    text: piece.to_owned(),
                });
            }
        }
    }
    while lines.len() > text.split('\n').count() {
        lines.pop();
    }
    lines
}

fn push_token(token: &Token, inline: bool, out: &mut String) {
    let content = token.text.as_str();
    if token.kind == TokenKind::Normal && content.chars().all(char::is_whitespace) {
        out.push_str(content);
        return;
    }
    out.push('\\');
    out.push_str(token.kind.latex_macro());
    out.push('{');
    for ch in content.chars() {
        match ch {
            '\\' => out.push_str("\\textbackslash{}"),
            '`' => out.push_str("\\textasciigrave{}"),
            '\'' => out.push_str("\\textquotesingle{}"),
            '-' => out.push_str("{-}"),
            '~' => out.push_str("\\textasciitilde{}"),
            '^' => out.push_str("\\^{}"),
            '<' => out.push_str("\\textless{}"),
            '>' => out.push_str("\\textgreater{}"),
            '|' if inline => out.push_str("\\VerbBar{}"),
            '{' | '}' | '%' | '_' | '&' | '#' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out.push('}');
}

/// Math source that can be followed by its closing delimiter: a comment on the
/// last line needs a line end first.
fn math_source(source: &str) -> Cow<'_, str> {
    let has_comment = source.lines().last().is_some_and(|line| {
        line.match_indices('%')
            .any(|(index, _)| !line[..index].ends_with('\\'))
    });
    if has_comment && !source.ends_with('\n') {
        format!("{source}\n").into()
    } else {
        source.into()
    }
}
