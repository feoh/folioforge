//! Native Beamer slide writer built on the LaTeX engine.
use crate::latex::engine::{
    Engine, Section, Slides, attribute, has_class, in_language, sets_language,
};
use crate::latex::escape::{decompose_text, label};
use crate::passes::effective_slide_level;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template;
use crate::tex_layout::Doc;
use folio_core::model::{Attr, Block, Document, Inline};
use folio_core::resource::ConversionContext;

pub struct BeamerWriter;

impl Writer for BeamerWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        validate_options(options)?;
        let options = &crate::latex::variables::effective_options(document, options);
        let decomposed = options.markup.ascii.then(|| decompose_text(document));
        let document = decomposed.as_ref().unwrap_or(document);
        let (document, bibliography_title) =
            crate::latex::citations::without_references(document, options.cite_method);
        let document = document.as_ref();
        let level = effective_slide_level(document, options.slide_level);
        let mut engine = Engine::new(
            options,
            Some(Slides {
                level,
                incremental: options.incremental.unwrap_or(false),
            }),
        );
        let mut variables = template::begin(document, options, &mut engine)?;
        let body = engine.slide_show(&document.blocks);
        if let Some(variables) = &mut variables {
            if let Some(title) = &bibliography_title {
                let title = template::FragmentWriter::inlines(&mut engine, title)?;
                variables.define("biblio-title", title);
            }
            crate::latex::variables::define(variables, document, options, &engine);
        }
        let output = template::finish("beamer", options, variables, body.into())?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("beamer", format!("failed writing output: {error}")))
    }
}

fn validate_options(options: &FormatOptions) -> Result<(), FormatError> {
    crate::highlight::validate_style(&options.syntax_highlighting, "beamer")
}

/// Options that `\begin{frame}` accepts as classes of the slide heading.
const FRAME_OPTIONS: &[&str] = &[
    "allowdisplaybreaks",
    "allowframebreaks",
    "fragile",
    "b",
    "c",
    "t",
    "s",
    "environment",
    "label",
    "plain",
    "shrink",
    "standout",
    "noframenumbering",
    "squeeze",
];

struct Frame<'b> {
    /// Attributes and text of the frame's own heading.
    title: Option<(&'b Attr, &'b [Inline])>,
    /// A heading above the slide level names the frame without labelling it.
    is_section: bool,
    content: &'b [Block],
}

impl Engine<'_> {
    fn slide_show(&mut self, blocks: &[Block]) -> Doc {
        let level = self.slides.map_or(1, |slides| slides.level);
        let starts_itself = blocks
            .first()
            .is_some_and(|block| starts_slide(block, level) || wraps_slide(block, level));
        // A Div around the Div of the first slide comes after an empty frame.
        let is_wrapped_twice = starts_itself
            && matches!(
                blocks.first(),
                Some(Block::Div(_, children)) if matches!(children.first(), Some(Block::Div(..)))
            );
        self.slides_from(
            blocks,
            None,
            !starts_itself,
            blocks.is_empty() || is_wrapped_twice,
            true,
        )
    }

    /// `is_framed` says whether loose content belongs in a frame, `is_open`
    /// whether a frame has started even if no content follows. Rules split
    /// slides only outside of divisions.
    pub(crate) fn slides_from<'b>(
        &mut self,
        blocks: &'b [Block],
        mut section: Option<(&'b Attr, &'b [Inline])>,
        mut is_framed: bool,
        mut is_open: bool,
        rules_split: bool,
    ) -> Doc {
        let level = self.slides.map_or(1, |slides| slides.level);
        let mut result = Doc::empty();
        let mut rest = blocks;
        let mut title = None;
        loop {
            let count = rest
                .iter()
                .position(|block| {
                    if self.is_marked_section {
                        wraps_slide(block, level)
                            && matches!(block, Block::Div(attr, _) if is_marked(attr))
                    } else if matches!(block, Block::HorizontalRule) {
                        // After the slides of an inner Div no frame is open.
                        // Pandoc leaves what follows there outside of all
                        // frames, where Beamer does not print it.
                        rules_split || !is_framed
                    } else {
                        starts_slide(block, level) || wraps_slide(block, level)
                    }
                })
                .unwrap_or(rest.len());
            let (content, following) = rest.split_at(count);
            let rendered = if is_open || is_framed && !content.is_empty() {
                self.frame(&Frame {
                    title: title.or(section),
                    is_section: title.is_none(),
                    content,
                })
            } else {
                self.slide_body(content)
            };
            result = result.above_blank(rendered);
            let Some((boundary, after)) = following.split_first() else {
                return result;
            };
            rest = after;
            title = None;
            section = None;
            is_framed = true;
            is_open = true;
            match boundary {
                Block::Header(found, attr, heading) if *found < level && sets_language(attr) => {
                    let count = rest
                        .iter()
                        .position(|next| {
                            matches!(next, Block::Header(inner, _, _) if inner <= found)
                                || wraps_slide(next, *found)
                        })
                        .unwrap_or(rest.len());
                    let (content, following) = rest.split_at(count);
                    rest = following;
                    let start = self.heading(*found, attr, heading);
                    let slides =
                        self.slides_from(content, Some((attr, heading)), true, false, rules_split);
                    result = result.above_blank(in_language(attr, start.above_blank(slides)));
                    is_open = false;
                }
                Block::Header(found, attr, heading) if *found < level => {
                    let rendered = self.heading(*found, attr, heading);
                    result = result.above_blank(rendered);
                    section = Some((attr, heading));
                    is_open = false;
                }
                Block::Header(_, attr, heading) => title = Some((attr, heading)),
                Block::Div(attr, children) => {
                    if let Some(section) = Section::of_div(attr, children) {
                        let rendered = if section.level < level {
                            self.section_slides(attr, &section)
                        } else {
                            let attr = self.merged(attr, section.heading);
                            self.frame(&Frame {
                                title: Some((&attr, section.title)),
                                is_section: false,
                                content: section.content,
                            })
                        };
                        result = result.above_blank(rendered);
                    } else {
                        self.is_div_on_slide = true;
                        let rendered = self.block_with_deferred_notes(boundary);
                        result = result.above_blank(rendered);
                    }
                    is_framed = false;
                    is_open = false;
                }
                // A slide heading right after a rule makes the only slide.
                _ => {
                    is_open = !matches!(
                        rest.first(),
                        Some(Block::Header(found, _, _)) if *found == level
                    );
                }
            }
        }
    }

    /// A Div that is a section above the slide level, with its slides.
    fn section_slides(&mut self, wrapper: &Attr, section: &Section<'_>) -> Doc {
        let mut attr = merged(wrapper, section.heading);
        let own = &section.heading.identifier;
        let mut start = Doc::empty();
        if !own.is_empty() && *own != attr.identifier {
            start = target(wrapper);
            attr.identifier.clone_from(own);
        }
        // The classes of the Div say nothing about the number of the heading.
        let heading_attr = Attr {
            classes: section.heading.classes.clone(),
            ..attr.clone()
        };
        let heading = self.heading(section.level, &heading_attr, section.title);
        let slides = self.slides_from(
            section.content,
            Some((&attr, section.title)),
            true,
            false,
            false,
        );
        start.above(in_language(&attr, heading.above_blank(slides)))
    }

    /// Attributes of a frame or box for a Div that is a section. A section
    /// inside a list or a quotation only has the identifier of its Div.
    fn merged(&self, wrapper: &Attr, heading: &Attr) -> Attr {
        let mut attr = merged(wrapper, heading);
        if self.is_marked_section {
            attr.identifier.clone_from(&wrapper.identifier);
        }
        attr
    }

    fn frame(&mut self, frame: &Frame<'_>) -> Doc {
        let mut options: Vec<String> = Vec::new();
        let is_fragile = frame.content.iter().any(block_has_code);
        if is_fragile
            && !frame
                .title
                .is_some_and(|(attr, _)| has_class(attr, "fragile"))
        {
            options.push("fragile".into());
        }
        if let Some((attr, _)) = frame.title {
            for class in &attr.classes {
                if FRAME_OPTIONS.contains(&class.as_str()) && !options.contains(class) {
                    options.push(class.clone());
                }
            }
            for (key, value) in &attr.key_values {
                if FRAME_OPTIONS.contains(&key.as_str()) {
                    options.push(format!("{key}={value}"));
                }
            }
            if let Some(extra) = attribute(attr, "frameoptions") {
                options.push(extra.to_owned());
            }
        }
        let mut start = Doc::from("\\begin{frame}");
        if !options.is_empty() {
            start.push(format!("[{}]", options.join(",")));
        }
        if let Some((attr, title)) = frame.title {
            self.line_has_text = false;
            let title = self.inlines(title);
            start.push(title.inside("{", "}"));
            if !frame.is_section {
                start = start.above(target(attr));
            }
        }
        let is_nested = std::mem::replace(&mut self.is_in_frame, true);
        let mut body = self.slide_body(frame.content);
        self.is_in_frame = is_nested;
        if let Some((attr, _)) = frame.title.filter(|_| !frame.is_section) {
            body = in_language(attr, body);
        }
        start
            .above(body.chomp_keeping_line_ends())
            .above("\\end{frame}")
    }

    /// Slide content. Headings open titled boxes that nest by level.
    pub(crate) fn slide_body(&mut self, blocks: &[Block]) -> Doc {
        let Some(slides) = self.slides else {
            return self.blocks(blocks);
        };
        let mut result = Doc::empty();
        let mut rest = blocks;
        while let Some((block, after)) = rest.split_first() {
            rest = after;
            let marked_only = self.is_marked_section;
            let (level, attr, title, content) = match block {
                Block::Header(level, attr, title) if !marked_only => {
                    let count = rest
                        .iter()
                        .position(|next| {
                            matches!(next, Block::Header(inner, _, _) if inner <= level)
                                || wraps_slide(next, *level)
                        })
                        .unwrap_or(rest.len());
                    let (content, following) = rest.split_at(count);
                    rest = following;
                    (*level, attr.clone(), title.as_slice(), content)
                }
                Block::Div(attr, children)
                    if (!marked_only || is_marked(attr))
                        && let Some(section) = Section::of_div(attr, children) =>
                {
                    if section.level < slides.level {
                        let rendered = self.section_slides(attr, &section);
                        result = result.above_blank(rendered);
                        continue;
                    }
                    let attr = self.merged(attr, section.heading);
                    (section.level, attr, section.title, section.content)
                }
                _ => {
                    self.is_div_on_slide = !marked_only && matches!(block, Block::Div(..));
                    let rendered = self.block_with_deferred_notes(block);
                    result = result.above_blank(rendered);
                    continue;
                }
            };
            let attr = &attr;
            let rendered = if level < slides.level {
                let heading = self.heading(level, attr, title);
                let inner = self.slides_from(content, Some((attr, title)), true, false, false);
                in_language(attr, heading.above_blank(inner))
            } else if level == slides.level && slides.level > 0 {
                self.frame(&Frame {
                    title: Some((attr, title)),
                    is_section: false,
                    content,
                })
            } else {
                let name = if has_class(attr, "example") {
                    "exampleblock"
                } else if has_class(attr, "alert") {
                    "alertblock"
                } else {
                    "block"
                };
                self.line_has_text = false;
                let title = self.inlines(title);
                let content = self.slide_body(content);
                let block = title
                    .inside(format!("\\begin{{{name}}}{{"), "}")
                    .above(target(attr))
                    .above(content.chomp_keeping_line_ends())
                    .above(format!("\\end{{{name}}}"));
                in_language(attr, block)
            };
            result = result.above_blank(rendered);
        }
        result
    }
}

/// Whether a Div says that it is a section.
pub(crate) fn is_marked(attr: &Attr) -> bool {
    attr.classes.first().is_some_and(|class| class == "section")
}

/// The wrapper's identifier and the heading's values win, and the classes of
/// both apply, those of the heading first.
fn merged(wrapper: &Attr, heading: &Attr) -> Attr {
    let mut attr = wrapper.clone();
    attr.key_values
        .retain(|(key, _)| attribute(heading, key).is_none());
    if attr.identifier.is_empty() {
        attr.identifier.clone_from(&heading.identifier);
    }
    attr.classes.clone_from(&heading.classes);
    for class in &wrapper.classes {
        if !attr.classes.contains(class) {
            attr.classes.push(class.clone());
        }
    }
    attr.key_values.extend(heading.key_values.iter().cloned());
    attr
}

fn starts_slide(block: &Block, slide_level: i64) -> bool {
    match block {
        Block::Header(level, _, _) => *level <= slide_level,
        Block::HorizontalRule => true,
        _ => false,
    }
}

/// Whether the block is a `Div` that starts with a heading at `slide_level` or
/// above, which ends the section before it.
pub(crate) fn wraps_slide(block: &Block, slide_level: i64) -> bool {
    let mut block = block;
    while let Block::Div(_, children) = block {
        match children.first() {
            Some(Block::Header(level, _, _)) => return *level <= slide_level,
            Some(first) => block = first,
            None => return false,
        }
    }
    false
}

fn target(attr: &Attr) -> Doc {
    if attr.identifier.is_empty() {
        return Doc::empty();
    }
    format!(
        "\\protect\\phantomsection\\label{{{}}}",
        label(&attr.identifier)
    )
    .into()
}

fn block_has_code(block: &Block) -> bool {
    match block {
        Block::CodeBlock(..) => true,
        Block::Plain(inlines) | Block::Para(inlines) => has_code(inlines),
        Block::Header(_, _, inlines) => has_code(inlines),
        Block::LineBlock(lines) => lines.iter().any(|line| has_code(line)),
        Block::BlockQuote(children) | Block::Div(_, children) => {
            children.iter().any(block_has_code)
        }
        Block::Figure(_, caption, children) => {
            children.iter().chain(&caption.long).any(block_has_code)
        }
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter().flatten().any(block_has_code)
        }
        Block::DefinitionList(items) => items.iter().any(|(term, definitions)| {
            has_code(term) || definitions.iter().flatten().any(block_has_code)
        }),
        Block::Table(table) => {
            table.caption.long.iter().any(block_has_code)
                || table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
                    )
                    .chain(&table.foot.rows)
                    .flat_map(|row| &row.cells)
                    .flat_map(|cell| &cell.blocks)
                    .any(block_has_code)
        }
        Block::RawBlock(..) | Block::HorizontalRule => false,
    }
}

fn has_code(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Code(..) => true,
        Inline::Note(blocks) => blocks.iter().any(block_has_code),
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Quoted(_, children)
        | Inline::Cite(_, children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _)
        | Inline::Span(_, children) => has_code(children),
        _ => false,
    })
}
