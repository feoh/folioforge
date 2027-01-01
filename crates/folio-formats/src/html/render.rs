//! Rendering of document blocks and inlines as HTML.

use super::attributes::{
    Dimension, Naming, RepeatedAttributes, attributes, borrow_pairs, dimension,
    identifier_and_classes, key_values, merge_style, push_classes, push_identifier,
};
use super::flow::{Flow, Heading, Section, is_role};
use super::markup::{Attributes, Markup};
use super::output_identifier;
use crate::docx::writer::tables::stringify_blocks;
use crate::registry::{BlockPosition, CaptionPosition, FormatOptions, MathMethod};
use crate::slides::SlideFormat;
use folio_core::model::{
    Attr, Block, Caption, Inline, ListAttributes, ListNumberStyle, MathType, QuoteType, Target,
};

pub(crate) struct Renderer<'a> {
    pub format: &'static str,
    pub html5: bool,
    pub slides: Option<SlideFormat>,
    /// Deepest heading level that starts a slide.
    pub slide_level: i64,
    pub options: &'a FormatOptions,
    /// Shared by the renderers of all parts of the output.
    pub(crate) repeated: &'a RepeatedAttributes,
    /// Put before every identifier.
    pub identifier_prefix: String,
    /// Whether lists here are revealed one item at a time.
    pub incremental: bool,
    /// Whether the slides being rendered already share a reveal.js stack.
    pub in_slide_stack: bool,
    /// Whether this is a part of a slide that can have pauses.
    pub in_slide: bool,
    pub has_highlight: bool,
    pub has_math: bool,
    /// Whether a quotation was marked up as an element.
    pub has_q_tags: bool,
    /// The entry spacing of the last bibliography, once there was one.
    pub bibliography: Option<Option<i64>>,
    /// The book this page is part of.
    pub book: Option<super::book::Book>,
    /// Where links lead when the output has several files.
    pub link_targets: Option<super::book::LinkTargets<'a>>,
    pub(super) code_blocks: usize,
    notes: Vec<Markup>,
    /// Notes that are written already, and in how many places.
    pub(super) written_notes: usize,
    note_places: usize,
    /// Put before the identifier of the next place with notes.
    pub(super) note_place_prefix: &'static str,
    /// Where notes go in what is being rendered.
    note_position: BlockPosition,
    /// Whether the sections here have the notes of their blocks after them,
    /// which holds in a block that is not in another.
    has_notes_after_sections: bool,
    /// Of a heading without an element. Pandoc repeats it on the notes that
    /// follow the heading.
    heading_identifier: Option<String>,
    pub(super) in_link: bool,
    in_citation: bool,
    /// Paragraphs of a bibliography entry are not marked up as such.
    in_bibliography_entry: bool,
}

/// How the blocks of a container are laid out.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Spacing {
    Lines,
    /// Columns sit side by side, so nothing may come between them.
    None,
}

impl<'a> Renderer<'a> {
    pub fn new(
        format: &'static str,
        html5: bool,
        slides: Option<SlideFormat>,
        options: &'a FormatOptions,
        repeated: &'a RepeatedAttributes,
    ) -> Self {
        Self {
            format,
            html5,
            slides,
            slide_level: 0,
            options,
            repeated,
            identifier_prefix: options.identifier_prefix.clone(),
            incremental: options.incremental.unwrap_or(false),
            in_slide_stack: false,
            in_slide: false,
            has_highlight: false,
            has_math: false,
            has_q_tags: false,
            bibliography: None,
            book: None,
            link_targets: None,
            code_blocks: 0,
            notes: Vec::new(),
            written_notes: 0,
            note_places: 0,
            note_place_prefix: "",
            note_position: options.markup.reference_location,
            has_notes_after_sections: false,
            heading_identifier: None,
            in_link: false,
            in_citation: false,
            in_bibliography_entry: false,
        }
    }

    pub fn flows(&mut self, flows: &[Flow<'_>], out: &mut Markup) {
        self.flows_spaced(flows, Spacing::Lines, out);
    }

    fn flows_spaced(&mut self, flows: &[Flow<'_>], spacing: Spacing, out: &mut Markup) {
        let section_ends = if self.note_position == BlockPosition::Section {
            // Only sections with a heading have notes of their own.
            section_ends(flows, |flow| matches!(flow, Flow::Section(_)))
        } else if self.has_notes_after_sections {
            section_ends(flows, |flow| flow.is_section())
        } else {
            Vec::new()
        };
        let mut section_ends = section_ends.iter().peekable();
        let mut items = Vec::with_capacity(flows.len());
        // The headings without an element whose sections are open.
        let mut open = OpenHeadings::default();
        for (index, flow) in flows.iter().enumerate() {
            while let Some((_, notes)) = section_ends.next_if(|(end, _)| *end == index) {
                items.push((notes, spacing));
            }
            if let Some(level) = flow.leading_level() {
                open.close_from(level);
            }
            // Only the sections of a container are laid out as it says, not
            // what is in them.
            let spacing = if open.0.is_empty() {
                spacing
            } else {
                Spacing::Lines
            };
            if matches!(flow, Flow::SectionEnd) {
                open.close_merged();
                if !self.in_slide {
                    continue;
                }
            }
            items.push((flow, spacing));
            if let Flow::Heading(heading) = flow {
                open.0.push(heading);
                if self.is_section_blank(heading.level, &flows[index + 1..]) {
                    items.push((&Flow::Empty, Spacing::Lines));
                }
            }
        }
        items.extend(section_ends.map(|(_, notes)| (notes, spacing)));
        self.join(&items, out, |renderer, flow, out| {
            // Only blocks that are not inside another have their notes there.
            // Sections do not count as blocks around others.
            let position = renderer.note_position;
            let after_sections = renderer.has_notes_after_sections;
            let is_place = position == BlockPosition::Block || after_sections;
            if !(is_place && flow.is_section()) {
                if position == BlockPosition::Block
                    && matches!(flow, Flow::Block(_) | Flow::Div(..))
                {
                    renderer.note_position = BlockPosition::Document;
                }
                renderer.has_notes_after_sections = position == BlockPosition::Block;
            }
            renderer.flow(flow, out);
            renderer.note_position = position;
            renderer.has_notes_after_sections = after_sections;
            if position == BlockPosition::Block && !renderer.is_hidden(flow) {
                if let Flow::Heading(heading) = flow {
                    renderer.heading_identifier = Some(heading.identifier)
                        .filter(|identifier| !identifier.is_empty())
                        .map(|identifier| format!("{}{identifier}", renderer.identifier_prefix));
                }
                renderer.notes_after(out);
                renderer.heading_identifier = None;
            }
        });
    }

    /// The notes collected so far on lines of their own.
    fn notes_after(&mut self, out: &mut Markup) {
        if !self.notes.is_empty() {
            out.newline();
            self.footnotes(out);
        }
    }

    /// The notes of a block that is not rendered as an item of its container.
    pub(crate) fn block_notes(&mut self, out: &mut Markup) {
        if self.note_position == BlockPosition::Block {
            self.notes_after(out);
        }
    }

    /// The notes of a section, before its end tag.
    pub(crate) fn section_notes(&mut self, out: &mut Markup) {
        if self.note_position == BlockPosition::Section {
            self.notes_after(out);
        }
    }

    /// The notes after a section that has no element or is in another block.
    fn notes_after_section(&mut self, out: &mut Markup) {
        let position = self.note_position;
        if position != BlockPosition::Section {
            self.note_position = BlockPosition::Block;
        }
        self.footnotes(out);
        self.note_position = position;
    }

    /// Whether the section a heading starts has blocks, but none that shows.
    fn is_section_blank(&self, level: i64, following: &[Flow<'_>]) -> bool {
        let hidden = following
            .iter()
            .take_while(|flow| self.is_hidden(*flow))
            .count();
        hidden > 0
            && following.get(hidden).is_none_or(|flow| {
                matches!(flow, Flow::SectionEnd)
                    || flow.leading_level().is_some_and(|next| next <= level)
            })
    }

    fn is_hidden(&self, item: &impl Item) -> bool {
        item.is_place_for_notes() && self.notes.is_empty()
            || item.block().is_some_and(|block| self.is_omitted(block))
            || item.div().is_some_and(|attr| self.drops_notes(attr))
    }

    fn flow(&mut self, flow: &Flow<'_>, out: &mut Markup) {
        match flow {
            Flow::Empty | Flow::SectionEnd => {}
            Flow::SectionNotes(_) => self.notes_after_section(out),
            Flow::Block(block) => self.block(block, out),
            Flow::Heading(heading) => {
                let repeated = self.repeated;
                let (mut attributes, own) = repeated.during(|| self.heading_attributes(heading));
                push_identifier(&mut attributes, self.naming(), heading.identifier);
                self.heading(heading, heading_tag(heading.level), attributes, out);
                repeated.move_to_end(own);
            }
            Flow::Section(section) => {
                if self.slides.is_some() && self.is_slide(section) {
                    self.slide(section, out);
                } else {
                    self.section(section, out);
                }
            }
            Flow::Div(attr, children) if is_wrapper(attr, children.len()) => {
                self.wrapped_child(attr, &children[0], out, |renderer, flow, out| {
                    renderer.flow(flow, out);
                });
            }
            Flow::Div(attr, children) => self.div(attr, out, |renderer, spacing, out| {
                renderer.flows_spaced(children, spacing, out);
            }),
        }
    }

    pub(crate) fn blocks(&mut self, blocks: &[Block], out: &mut Markup) {
        self.blocks_spaced(blocks, Spacing::Lines, out);
    }

    fn blocks_spaced(&mut self, blocks: &[Block], spacing: Spacing, out: &mut Markup) {
        self.join(
            &blocks
                .iter()
                .map(|block| (block, spacing))
                .collect::<Vec<_>>(),
            out,
            |renderer, block, out| {
                let after_sections = renderer.has_notes_after_sections;
                let is_section = after_sections && is_section(block);
                renderer.has_notes_after_sections = is_section;
                renderer.block(block, out);
                renderer.has_notes_after_sections = after_sections;
                if is_section && !renderer.notes.is_empty() {
                    out.newline();
                    renderer.notes_after_section(out);
                }
            },
        );
    }

    /// Render items, each set off from the one before it as its spacing says.
    /// On slides, what follows a pause gets a container that is revealed
    /// separately, up to the end of the section that the pause is in.
    fn join<T: Item>(
        &mut self,
        items: &[(&T, Spacing)],
        out: &mut Markup,
        mut render: impl FnMut(&mut Self, &T, &mut Markup),
    ) {
        /// Open sections and pauses, innermost last.
        enum Open {
            Section(i64),
            Pause,
        }
        let pause_class = self
            .slides
            .filter(|_| self.in_slide)
            .map(SlideFormat::pause_class);
        let mut first = true;
        let mut separate = |item: &T, spacing: Spacing, out: &mut Markup| {
            let is_apart = spacing == Spacing::Lines || item.is_place_for_notes();
            if !std::mem::take(&mut first) && is_apart {
                out.newline();
            }
        };
        let mut open = Vec::new();
        let close_pause = |out: &mut Markup| {
            out.newline();
            out.close("div");
        };
        for (index, &(item, spacing)) in items.iter().enumerate() {
            let Some(class) = pause_class else {
                if self.is_hidden(item) {
                    if self.discard(item, &mut render) {
                        separate(item, spacing, out);
                        out.newline();
                        self.notes_after_section(out);
                    }
                } else {
                    separate(item, spacing, out);
                    render(self, item, out);
                }
                continue;
            };
            if item.ends_section() {
                while let Some(ended) = open.pop() {
                    match ended {
                        Open::Pause => close_pause(out),
                        Open::Section(_) => break,
                    }
                }
                continue;
            }
            if item.block().is_some_and(is_pause) {
                if matches!(open.last(), Some(Open::Pause)) {
                    open.pop();
                    close_pause(out);
                }
                // A pause before another one or before nothing has no part.
                let has_part = items.get(index + 1).is_some_and(|(next, _)| {
                    !next.block().is_some_and(is_pause)
                        && !next.ends_section()
                        && !next.leading_level().is_some_and(|level| {
                            open.iter()
                                .any(|open| matches!(open, Open::Section(outer) if level <= *outer))
                        })
                });
                if has_part {
                    separate(item, spacing, out);
                    out.open("div", &[("class".into(), class.into())]);
                    open.push(Open::Pause);
                }
                continue;
            }
            if let Some(level) = item.leading_level() {
                while let Some(section) = open
                    .iter()
                    .rposition(|open| matches!(open, Open::Section(_)))
                    .filter(|at| matches!(open[*at], Open::Section(outer) if level <= outer))
                {
                    for ended in open.drain(section..).rev() {
                        if matches!(ended, Open::Pause) {
                            close_pause(out);
                        }
                    }
                }
            }
            if self.is_hidden(item) {
                if self.discard(item, &mut render) {
                    separate(item, spacing, out);
                    out.newline();
                    self.notes_after_section(out);
                }
            } else {
                separate(item, spacing, out);
                render(self, item, out);
            }
            if item.is_heading()
                && let Some(level) = item.leading_level()
            {
                open.push(Open::Section(level));
            }
        }
        for ended in open.into_iter().rev() {
            if matches!(ended, Open::Pause) {
                close_pause(out);
            }
        }
    }

    /// Pass over an item that is not shown. Speaker notes can have footnotes
    /// and code, which still count for the rest of the page. Returns whether
    /// there are footnotes to write in its place.
    fn discard<T: Item>(
        &mut self,
        item: &T,
        render: &mut impl FnMut(&mut Self, &T, &mut Markup),
    ) -> bool {
        let Some(attr) = item.div().filter(|attr| self.drops_notes(attr)) else {
            return false;
        };
        // A section in the speaker notes takes its footnotes along, but not
        // those from before.
        let position = self.note_position;
        let after_sections = std::mem::take(&mut self.has_notes_after_sections);
        if position == BlockPosition::Section || !self.notes.is_empty() {
            self.note_position = BlockPosition::Document;
        }
        render(self, item, &mut Markup::default());
        self.note_position = position;
        self.has_notes_after_sections = after_sections;
        let ends_section = after_sections && has_section_class(attr);
        (position == BlockPosition::Block || ends_section) && !self.notes.is_empty()
    }

    /// Whether a block leaves no trace, not even an empty line.
    pub(super) fn is_omitted(&self, block: &Block) -> bool {
        match block {
            Block::Para(_) if self.options.has_extension("empty_paragraphs", false) => false,
            Block::Para(inlines) | Block::Plain(inlines) => inlines.iter().all(|inline| {
                matches!(inline, Inline::RawInline(format, source)
                    if !self.accepts_raw(format)
                        && !is_math_environment(format, source)
                        && !self.is_mathjax_reference(format, source))
            }),
            Block::RawBlock(format, source) => {
                !self.accepts_raw(format) && !is_math_environment(format, source)
            }
            _ => false,
        }
    }

    /// Whether a Div holds speaker notes the slide format has no place for.
    fn drops_notes(&self, attr: &Attr) -> bool {
        self.slides
            .is_some_and(|format| format.speaker_notes() == crate::slides::SpeakerNotes::Dropped)
            && attr.classes.iter().any(|class| class == "notes")
    }

    fn accepts_raw(&self, format: &str) -> bool {
        let format = format.to_ascii_lowercase();
        match format.as_str() {
            "html5" => self.html5,
            "html" | "html4" | "slidy" | "s5" | "slideous" | "dzslides" | "revealjs" => true,
            "epub" => self.format == "epub2" || self.format == "epub3",
            _ => false,
        }
    }

    fn is_mathjax_reference(&self, format: &str, source: &str) -> bool {
        matches!(self.options.math_method, Some(MathMethod::MathJax { .. }))
            && is_equation_reference(format, source)
    }

    fn block(&mut self, block: &Block, out: &mut Markup) {
        match block {
            Block::Plain(inlines) => self.inlines(inlines, out),
            Block::Para(inlines) if self.in_bibliography_entry => self.inlines(inlines, out),
            Block::Para(inlines) => {
                out.open("p", &[]);
                self.inlines(inlines, out);
                out.close("p");
            }
            Block::Header(level, attr, title) => {
                let heading = Heading {
                    level: *level,
                    attr,
                    identifier: &attr.identifier,
                    title,
                    number: self.given_number(attr),
                    merged: false,
                };
                let mut attributes = Attributes::new();
                push_identifier(&mut attributes, self.naming(), &attr.identifier);
                let repeated = self.repeated;
                let (others, own) = repeated.during(|| self.heading_attributes(&heading));
                attributes.extend(others);
                self.heading(&heading, heading_tag(*level), attributes, out);
                repeated.move_to_end(own);
            }
            Block::LineBlock(lines) => {
                out.open("div", &[("class".into(), "line-block".into())]);
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        self.line_break(out);
                    }
                    self.inlines(line, out);
                }
                out.close("div");
            }
            Block::CodeBlock(attr, source) => self.code_block(attr, source, out),
            Block::RawBlock(format, source) => self.raw(format, source, out),
            Block::HorizontalRule => out.void("hr", &[]),
            Block::BlockQuote(blocks) => self.block_quote(blocks, out),
            Block::Div(attr, blocks) if is_wrapper(attr, blocks.len()) => {
                self.wrapped_child(attr, &blocks[0], out, |renderer, block, out| {
                    renderer.block(block, out);
                });
            }
            Block::Div(attr, blocks) => {
                let mut has_heading = false;
                let without_class;
                let attr = match (attr.classes.split_first(), blocks.split_first()) {
                    // A section that readers put around a heading and its contents.
                    (
                        Some((section, classes)),
                        Some((Block::Header(level, heading, title), rest)),
                    ) if section == "section" => {
                        let is_slide = self.slides.is_some() && *level <= self.slide_level;
                        if is_slide || self.wraps_sections() {
                            let section = Section {
                                heading: Heading {
                                    level: *level,
                                    attr: heading,
                                    identifier: &heading.identifier,
                                    title,
                                    number: self.given_number(heading),
                                    merged: true,
                                },
                                div: Some(attr),
                                flat: false,
                                keeps_heading: true,
                                is_untitled: false,
                                children: rest.iter().map(Flow::Block).collect(),
                            };
                            if is_slide {
                                self.slide(&section, out);
                            } else {
                                self.section(&section, out);
                            }
                            return;
                        }
                        let names_heading = attr.identifier.is_empty()
                            || heading.identifier.is_empty()
                            || attr.identifier == heading.identifier;
                        if names_heading
                            && classes == heading.classes
                            && attr.key_values == heading.key_values
                        {
                            self.named_heading(&attr.identifier, *level, heading, title, out);
                            if !rest.is_empty() {
                                out.newline();
                                self.blocks(rest, out);
                            }
                            self.section_notes(out);
                            return;
                        }
                        has_heading = true;
                        if self.html5 {
                            attr
                        } else {
                            without_class = Attr {
                                classes: classes.to_vec(),
                                ..attr.clone()
                            };
                            &without_class
                        }
                    }
                    _ => attr,
                };
                self.div(attr, out, |renderer, spacing, out| {
                    // A section has its blocks on lines of their own, also one
                    // of columns.
                    let spacing = if has_heading { Spacing::Lines } else { spacing };
                    renderer.blocks_spaced(blocks, spacing, out);
                    if has_heading {
                        renderer.section_notes(out);
                    }
                });
            }
            Block::BulletList(items) => self.bullet_list(items, out),
            Block::OrderedList(attributes, items) => {
                let attributes = self.ordered_list_attributes(*attributes);
                self.list("ol", &attributes, items, out);
            }
            Block::DefinitionList(items) => self.definition_list(items, out),
            Block::Figure(attr, caption, blocks) => self.figure(attr, caption, blocks, out),
            Block::Table(table) => self.table(table, out),
        }
    }

    /// The number that a heading inside another block shows. Such headings are
    /// not counted, but can have a number as an attribute.
    fn given_number(&self, attr: &Attr) -> Option<String> {
        attribute(attr, "number")
            .filter(|_| self.options.number_sections)
            .filter(|_| !attr.classes.iter().any(|class| class == "unnumbered"))
            .map(str::to_owned)
    }

    /// Whether a section inside another block gets an element with its level.
    fn wraps_sections(&self) -> bool {
        self.options.section_divs || self.epub_notes().is_some()
    }

    /// The heading of a section without an element, whose identifier it shows
    /// unless it has its own.
    fn named_heading(
        &mut self,
        identifier: &str,
        level: i64,
        attr: &Attr,
        title: &[Inline],
        out: &mut Markup,
    ) {
        let heading = Heading {
            level,
            attr,
            identifier,
            title,
            number: self.given_number(attr),
            merged: true,
        };
        let mut attributes = Attributes::new();
        push_identifier(&mut attributes, self.naming(), &attr.identifier);
        let repeated = self.repeated;
        let (others, own) = repeated.during(|| self.heading_attributes(&heading));
        attributes.extend(others);
        if attr.identifier.is_empty() {
            push_identifier(&mut attributes, self.naming(), identifier);
        }
        self.heading(&heading, heading_tag(level), attributes, out);
        repeated.move_to_end(own);
    }

    /// Heading attributes apart from the identifier, whose place depends on
    /// where the heading stands.
    fn heading_attributes(&self, heading: &Heading<'_>) -> Attributes {
        self.heading_attributes_with(heading, |_| true)
    }

    /// The attributes of a heading whose names are wanted.
    fn heading_attributes_with(
        &self,
        heading: &Heading<'_>,
        is_wanted: impl Fn(&str) -> bool,
    ) -> Attributes {
        let own = borrow_pairs(heading.attr).filter(|(name, _)| is_wanted(name));
        let mut attributes = Attributes::new();
        let deep = (heading.level > 6).then_some("heading");
        push_classes(
            &mut attributes,
            deep.into_iter()
                .chain(heading.attr.classes.iter().map(String::as_str)),
        );
        if self.html5 {
            attributes.extend(key_values(number_pair(heading).chain(own), self.naming()));
        } else {
            attributes.extend(key_values(
                own.filter(|(name, _)| is_html4_heading_attribute(name)),
                self.naming(),
            ));
        }
        attributes
    }

    fn heading(
        &mut self,
        heading: &Heading<'_>,
        tag: &str,
        attributes: Attributes,
        out: &mut Markup,
    ) {
        out.open(tag, &attributes);
        let hides_number = self.book.is_some_and(|book| book.hides_section_numbers);
        let number = (heading.number.as_ref()).filter(|number| !hides_number && !number.is_empty());
        if let Some(number) = number {
            out.open("span", &[("class".into(), "header-section-number".into())]);
            out.text(number);
            out.close("span");
            out.space();
        }
        self.inlines(heading.title, out);
        out.close(tag);
    }

    /// The heading at the start of a section element, which carries the
    /// identifier unless a merged Div has its own.
    pub(crate) fn section_heading(&mut self, section: &Section<'_>, tag: &str, out: &mut Markup) {
        let heading_id = section.heading.identifier;
        let mut attributes = Attributes::new();
        if section.keeps_heading
            || section
                .div
                .is_some_and(|div| !div.identifier.is_empty() && div.identifier != heading_id)
        {
            push_identifier(&mut attributes, self.naming(), heading_id);
        }
        let repeated = self.repeated;
        // The role belongs to the section, unless both have attributes of their own.
        let (others, own) = repeated.during(|| {
            self.heading_attributes_with(&section.heading, |name| {
                section.keeps_heading || !is_role(name)
            })
        });
        attributes.extend(others);
        self.heading(&section.heading, tag, attributes, out);
        repeated.move_to_end(own);
    }

    /// Attributes of a section element, with the classes of its kind first.
    pub(crate) fn section_attributes(&self, section: &Section<'_>, kinds: &[&str]) -> Attributes {
        let none = Attr::empty();
        let heading = if section.keeps_heading {
            &none
        } else {
            section.heading.attr
        };
        let div = section.div.unwrap_or(&none);
        let mut attributes = Attributes::new();
        push_identifier(
            &mut attributes,
            self.naming(),
            if div.identifier.is_empty() {
                &heading.identifier
            } else {
                &div.identifier
            },
        );
        let is_in_book = matches!(self.format, "epub2" | "epub3" | "chunkedhtml");
        // The class of a Div that is a section itself stays with the heading.
        let leaves_out_section = section.heading.merged || is_in_book;
        let own_classes = (heading.classes.iter())
            .filter(|class| !leaves_out_section || *class != "section")
            .chain(div.classes.iter().filter(|class| *class != "section"));
        let classes = (kinds.iter().copied()).chain(own_classes.map(String::as_str));
        push_classes(&mut attributes, classes);
        // Of the attributes of a Div that became one with its heading, the last
        // one with a name counts.
        let of_heading = section.heading.attribute_names();
        let mut names = std::collections::HashSet::new();
        let mut own = borrow_pairs(div)
            .rev()
            .filter(|(name, _)| section.keeps_heading || !of_heading.contains(name))
            .filter(|(name, _)| section.keeps_heading || names.insert(*name))
            .collect::<Vec<_>>();
        own.reverse();
        let mut pairs = number_pair(&section.heading)
            .chain(borrow_pairs(heading))
            .collect::<Vec<_>>();
        // In the parts of a book the last role and the last epub:type of a
        // heading count, and come before its other attributes.
        if is_in_book {
            let (mut roles, others) = pairs
                .into_iter()
                .partition::<Vec<_>, _>(|(name, _)| is_role(name));
            let mut names = std::collections::HashSet::new();
            roles.reverse();
            roles.retain(|(name, _)| {
                let is_last = names.insert(*name);
                if !is_last {
                    self.repeated.leave_out_role();
                }
                is_last
            });
            roles.reverse();
            roles.extend(others);
            pairs = roles;
        }
        own.extend(pairs);
        attributes.extend(key_values(own, self.naming()));
        attributes
    }

    pub(crate) fn section_tag(&self) -> &'static str {
        if self.html5 { "section" } else { "div" }
    }

    fn section(&mut self, section: &Section<'_>, out: &mut Markup) {
        let level = format!("level{}", section.heading.level);
        let kinds: &[&str] = match (section.flat, self.html5) {
            (true, _) => &[],
            (false, true) => &[&level],
            (false, false) => &["section", &level],
        };
        let repeated = self.repeated;
        let (attributes, own) = repeated.during(|| self.section_attributes(section, kinds));
        let tag = self.section_tag();
        out.open(tag, &attributes);
        out.newline();
        self.section_heading(section, heading_tag(section.heading.level), out);
        self.block_notes(out);
        self.lines_after(&section.children, out);
        self.section_notes(out);
        out.newline();
        out.close(tag);
        repeated.move_to_end(own);
    }

    /// Render items that follow something already on the current line.
    pub(crate) fn lines_after(&mut self, flows: &[Flow<'_>], out: &mut Markup) {
        let shows_nothing = |flow: &Flow<'_>| {
            self.in_slide && flow.block().is_some_and(is_pause) || matches!(flow, Flow::SectionEnd)
        };
        if !flows.iter().all(shows_nothing) {
            out.newline();
            self.flows(flows, out);
        }
    }

    /// Render the only child of a Div that readers add to carry attributes for
    /// a block that has none in the document model.
    fn wrapped_child<T: Item>(
        &mut self,
        attr: &Attr,
        child: &T,
        out: &mut Markup,
        render: impl FnOnce(&mut Self, &T, &mut Markup),
    ) {
        let mut attributes = identifier_and_classes(attr, self.naming());
        let (others, own) = self.repeated.during(|| {
            key_values(
                borrow_pairs(attr).filter(|(name, _)| *name != "wrapper"),
                self.naming(),
            )
        });
        attributes.extend(others);
        let mut part = out.part_with_attributes(attributes);
        render(self, child, &mut part);
        out.append(part);
        self.repeated.move_to_end(own);
    }

    fn div(
        &mut self,
        attr: &Attr,
        out: &mut Markup,
        content: impl FnOnce(&mut Self, Spacing, &mut Markup),
    ) {
        let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
        let notes = self
            .slides
            .filter(|_| has_class("notes"))
            .map(SlideFormat::speaker_notes);
        let outer = self.incremental;
        self.incremental = crate::writer::div_incremental(attr, outer);
        let outer_entry = self.in_bibliography_entry;
        self.in_bibliography_entry |= has_class("csl-entry");
        if attr.identifier == "refs" || has_class("csl-bib-body") {
            self.bibliography = Some(
                attr.key_values
                    .iter()
                    .find(|(name, _)| name == "entry-spacing")
                    .and_then(|(_, spacing)| spacing.parse().ok()),
            );
        }
        let is_section = self.html5 && has_class("section") && !has_class("notes");
        let classes = attr
            .classes
            .iter()
            .map(String::as_str)
            .filter(|class| !(is_section && *class == "section"))
            .filter(|class| {
                self.slides.is_none() || !matches!(*class, "incremental" | "nonincremental")
            })
            .collect::<Vec<_>>();
        let spacing = if has_class("columns") {
            Spacing::None
        } else {
            Spacing::Lines
        };
        let is_bare = classes.is_empty()
            && !attr.classes.is_empty()
            && !is_section
            && attr.identifier.is_empty()
            && attr.key_values.is_empty();
        if is_bare || notes == Some(crate::slides::SpeakerNotes::Dropped) {
            content(self, spacing, out);
            self.incremental = outer;
            self.in_bibliography_entry = outer_entry;
            return;
        }
        let mut attributes = Attributes::new();
        push_identifier(&mut attributes, self.naming(), &attr.identifier);
        push_classes(&mut attributes, classes);
        let is_width = |name: &str| has_class("column") && name == "width";
        let widths = borrow_pairs(attr)
            .filter(|(name, _)| is_width(name))
            .map(|(_, width)| format!("width:{width};"))
            .collect::<Vec<_>>();
        let computed = [
            (self.html5 && (attr.identifier == "refs" || has_class("csl-bib-body")))
                .then_some(("role", "list")),
            (self.html5 && has_class("csl-entry")).then_some(("role", "listitem")),
            (notes == Some(crate::slides::SpeakerNotes::Div)).then_some(("role", "note")),
        ];
        let (others, own) = self.repeated.during(|| {
            key_values(
                borrow_pairs(attr)
                    .filter(|(name, _)| !is_width(name))
                    .chain(widths.iter().map(|style| ("style", style.as_str())))
                    .chain(computed.into_iter().flatten()),
                self.naming(),
            )
        });
        attributes.extend(others);
        let tag = match notes {
            Some(crate::slides::SpeakerNotes::Aside) => "aside",
            _ if is_section => "section",
            _ => "div",
        };
        out.open(tag, &attributes);
        out.newline();
        content(self, spacing, out);
        out.newline();
        out.close(tag);
        self.repeated.move_to_end(own);
        self.incremental = outer;
        self.in_bibliography_entry = outer_entry;
    }

    fn block_quote(&mut self, blocks: &[Block], out: &mut Markup) {
        // On slides a quotation around one list switches how it is revealed.
        if self.slides.is_some()
            && let [
                list @ (Block::BulletList(_) | Block::OrderedList(..) | Block::DefinitionList(_)),
            ] = blocks
        {
            let outer = self.incremental;
            self.incremental = !outer;
            self.block(list, out);
            self.incremental = outer;
            return;
        }
        out.open("blockquote", &[]);
        out.newline();
        self.blocks(blocks, out);
        out.newline();
        out.close("blockquote");
    }

    pub(super) fn incremental_class(&self) -> Attributes {
        // reveal.js marks the items, everything else the list.
        if self.incremental && self.slides != Some(SlideFormat::RevealJs) {
            vec![("class".into(), "incremental".into())]
        } else {
            Attributes::new()
        }
    }

    pub(super) fn incremental_item_class(&self) -> Attributes {
        if self.incremental && self.slides == Some(SlideFormat::RevealJs) {
            vec![("class".into(), "fragment".into())]
        } else {
            Attributes::new()
        }
    }

    fn bullet_list(&mut self, items: &[Vec<Block>], out: &mut Markup) {
        let mut attributes = self.incremental_class();
        if items.iter().all(|item| task_item(item).is_some()) {
            attributes.push(("class".into(), "task-list".into()));
        }
        self.list("ul", &attributes, items, out);
    }

    fn ordered_list_attributes(&self, list: ListAttributes) -> Attributes {
        let mut attributes = self.incremental_class();
        if list.start != 1 {
            attributes.push(("start".into(), list.start.to_string()));
        }
        if list.style == ListNumberStyle::Example {
            attributes.push(("class".into(), "example".into()));
        }
        let (html5, css) = match list.style {
            ListNumberStyle::DefaultStyle => return attributes,
            ListNumberStyle::Decimal | ListNumberStyle::Example => ("1", "decimal"),
            ListNumberStyle::LowerAlpha => ("a", "lower-alpha"),
            ListNumberStyle::UpperAlpha => ("A", "upper-alpha"),
            ListNumberStyle::LowerRoman => ("i", "lower-roman"),
            ListNumberStyle::UpperRoman => ("I", "upper-roman"),
        };
        attributes.push(if self.html5 {
            ("type".into(), html5.into())
        } else {
            ("style".into(), format!("list-style-type: {css}"))
        });
        attributes
    }

    fn list(
        &mut self,
        tag: &str,
        attributes: &[(String, String)],
        items: &[Vec<Block>],
        out: &mut Markup,
    ) {
        out.open(tag, attributes);
        for item in items {
            out.newline();
            out.open("li", &self.incremental_item_class());
            self.list_item(item, out);
            out.close("li");
        }
        out.newline();
        out.close(tag);
    }

    fn list_item(&mut self, item: &[Block], out: &mut Markup) {
        let Some((checked, label)) = task_item(item) else {
            self.blocks(item, out);
            return;
        };
        let paragraph = matches!(item.first(), Some(Block::Para(_)));
        if paragraph {
            out.open("p", &[]);
        }
        out.open("label", &[]);
        let mut attributes = vec![("type".into(), "checkbox".into())];
        if checked {
            attributes.push(("checked".into(), String::new()));
        }
        out.void("input", &attributes);
        self.inlines(label, out);
        out.close("label");
        if paragraph {
            out.close("p");
        }
        if item.len() > 1 {
            out.newline();
            self.blocks(&item[1..], out);
        }
    }

    fn definition_list(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)], out: &mut Markup) {
        out.open("dl", &self.incremental_class());
        out.newline();
        for (term, definitions) in items {
            out.open("dt", &self.incremental_item_class());
            self.inlines(term, out);
            out.close("dt");
            out.newline();
            for (index, definition) in definitions.iter().enumerate() {
                if index > 0 {
                    out.newline();
                }
                out.open("dd", &self.incremental_item_class());
                out.newline();
                self.blocks(definition, out);
                out.newline();
                out.close("dd");
            }
            out.newline();
        }
        out.close("dl");
    }

    fn figure(&mut self, attr: &Attr, caption: &Caption, blocks: &[Block], out: &mut Markup) {
        let (tag, mut attributes_) = if self.html5 {
            ("figure", Attributes::new())
        } else {
            ("div", vec![("class".into(), "float".into())])
        };
        attributes_.extend(attributes(attr, self.naming()));
        out.open(tag, &attributes_);
        out.newline();
        let above = self.options.markup.figure_caption_position == Some(CaptionPosition::Above);
        // A caption above comes later too, so that its notes have higher numbers.
        let mut content = Markup::default();
        self.blocks(blocks, &mut content);
        content.newline();
        let below = if above {
            Some(content)
        } else {
            out.append(content);
            None
        };
        if !caption.long.is_empty() {
            let mut caption_attributes = Attributes::new();
            if !self.html5 {
                caption_attributes.push(("class".into(), "figcaption".into()));
            } else if image_repeats_caption(blocks, &caption.long) {
                caption_attributes.push(("aria-hidden".into(), "true".into()));
            }
            let caption_tag = if self.html5 { "figcaption" } else { "div" };
            out.open(caption_tag, &caption_attributes);
            self.blocks(&caption.long, out);
            out.close(caption_tag);
            out.newline();
        }
        if let Some(content) = below {
            out.append(content);
        }
        out.close(tag);
    }

    fn line_break(&mut self, out: &mut Markup) {
        out.void("br", &[]);
        out.newline();
    }

    fn raw(&mut self, format: &str, source: &str, out: &mut Markup) {
        if self.accepts_raw(format) {
            out.raw(source);
        } else if is_math_environment(format, source) {
            self.math(source, MathType::DisplayMath, out);
        }
    }

    pub(crate) fn inlines(&mut self, inlines: &[Inline], out: &mut Markup) {
        for inline in inlines {
            self.inline(inline, out);
        }
    }

    fn wrapped(&mut self, tag: &str, inlines: &[Inline], out: &mut Markup) {
        out.open(tag, &[]);
        self.inlines(inlines, out);
        out.close(tag);
    }

    fn inline(&mut self, inline: &Inline, out: &mut Markup) {
        match inline {
            Inline::Str(text) => out.text(text),
            Inline::Space => out.space(),
            Inline::SoftBreak => out.soft_break(),
            Inline::LineBreak => self.line_break(out),
            Inline::Emph(children) => self.wrapped("em", children, out),
            Inline::Underline(children) => self.wrapped("u", children, out),
            Inline::Strong(children) => self.wrapped("strong", children, out),
            Inline::Strikeout(children) => self.wrapped("del", children, out),
            Inline::Superscript(children) => self.wrapped("sup", children, out),
            Inline::Subscript(children) => self.wrapped("sub", children, out),
            Inline::SmallCaps(children) => {
                out.open("span", &[("class".into(), "smallcaps".into())]);
                self.inlines(children, out);
                out.close("span");
            }
            Inline::Quoted(_, children) if self.options.html_q_tags => {
                self.has_q_tags = true;
                self.wrapped("q", children, out);
            }
            Inline::Quoted(kind, children) => {
                let (open, close) = match kind {
                    QuoteType::SingleQuote => ("‘", "’"),
                    QuoteType::DoubleQuote => ("“", "”"),
                };
                out.raw(open);
                self.inlines(children, out);
                out.raw(close);
            }
            Inline::Code(attr, source) => self.code(attr, source, out),
            Inline::Math(kind, source) => self.math(source, *kind, out),
            Inline::RawInline(format, source) if self.is_mathjax_reference(format, source) => {
                self.math(source, MathType::InlineMath, out);
            }
            Inline::RawInline(format, source) => self.raw(format, source, out),
            Inline::Link(attr, children, target) => self.link(attr, children, target, out),
            Inline::Image(attr, children, target) => self.image(attr, children, target, out),
            Inline::Span(attr, children) => self.span(attr, children, out),
            Inline::Cite(citations, children) => {
                let mut attributes = vec![("class".into(), "citation".into())];
                if self.html5 {
                    let ids = citations
                        .iter()
                        .map(|citation| citation.id.as_str())
                        .collect::<Vec<_>>()
                        .join(" ");
                    attributes.push(("data-cites".into(), ids));
                }
                out.open("span", &attributes);
                let outer = std::mem::replace(&mut self.in_citation, true);
                self.inlines(children, out);
                self.in_citation = outer;
                out.close("span");
            }
            Inline::Note(blocks) => self.note(blocks, out),
        }
    }

    fn link(&mut self, attr: &Attr, children: &[Inline], target: &Target, out: &mut Markup) {
        if self.in_link {
            // HTML forbids nested links.
            let (attributes, own) = self.repeated.during(|| attributes(attr, self.naming()));
            out.open("span", &attributes);
            self.inlines(children, out);
            out.close("span");
            self.repeated.move_to_end(own);
            return;
        }
        let url = match target.url.strip_prefix('#') {
            Some(fragment) => self.fragment_url(fragment),
            None => target.url.clone(),
        };
        if self.obfuscated_link(attr, children, &url, out) {
            return;
        }
        let mut link = vec![("href".into(), self.url(&url))];
        let (others, own) = self.repeated.during(|| attributes(attr, self.naming()));
        link.extend(others);
        if self.html5 && self.in_citation && self.book.is_none() && target.url.starts_with("#ref-")
        {
            link.push(("role".into(), "doc-biblioref".into()));
        }
        if !target.title.is_empty() && !target.url.starts_with("mailto:") {
            link.push(("title".into(), target.title.clone()));
        }
        out.open("a", &link);
        self.in_link = true;
        self.inlines(children, out);
        self.in_link = false;
        out.close("a");
        self.repeated.move_to_end(own);
    }

    pub(super) fn naming(&self) -> Naming<'_> {
        Naming {
            html5: self.html5,
            epub2: self.format == "epub2",
            keeps_identifiers: self.keeps_identifiers(),
            prefix: &self.identifier_prefix,
            repeated: self.repeated,
        }
    }

    /// EPUB 2 pages get identifiers that the book has already made valid, and
    /// the ones made from titles stay as they are.
    pub(super) fn keeps_identifiers(&self) -> bool {
        self.html5 || self.epub_notes() == Some(super::book::BookNotes::Epub2)
    }

    /// The identifier of generated content such as a note.
    pub(super) fn generated_identifier(&self, name: impl std::fmt::Display) -> String {
        format!("{}{name}", self.identifier_prefix)
    }

    /// reveal.js routes slides through the URL fragment.
    pub(crate) fn fragment_prefix(&self) -> &'static str {
        if self.slides == Some(SlideFormat::RevealJs) {
            "/"
        } else {
            ""
        }
    }

    pub(super) fn url(&self, url: &str) -> String {
        if self.html5 {
            return url.to_owned();
        }
        let mut escaped = String::with_capacity(url.len());
        for character in url.chars() {
            if character.is_ascii_graphic()
                && !matches!(
                    character,
                    '<' | '>' | '|' | '"' | '{' | '}' | '[' | ']' | '^' | '`'
                )
            {
                escaped.push(character);
            } else {
                let mut buffer = [0; 4];
                for byte in character.encode_utf8(&mut buffer).bytes() {
                    escaped.push_str(&format!("%{byte:02X}"));
                }
            }
        }
        escaped
    }

    fn image(&mut self, attr: &Attr, children: &[Inline], target: &Target, out: &mut Markup) {
        let source_name = if self.slides == Some(SlideFormat::RevealJs) {
            "data-src"
        } else {
            "src"
        };
        // Unlike the target of a link, this one gets no identifier prefix.
        let url = match target.url.strip_prefix('#') {
            Some(fragment) => format!("#{}", output_identifier(fragment, self.keeps_identifiers())),
            None => target.url.clone(),
        };
        let mut image = vec![(source_name.into(), self.url(&url))];
        if !target.title.is_empty() {
            image.push(("title".into(), target.title.clone()));
        }
        image.extend(identifier_and_classes(attr, self.naming()));
        let mut style = Vec::new();
        let mut pixels = Attributes::new();
        for name in ["width", "height"] {
            match attribute(attr, name).and_then(dimension) {
                Some(Dimension::Css(length)) => style.push(format!("{name}:{length}")),
                Some(Dimension::Pixels(length)) => pixels.push((name.into(), length)),
                None => {}
            }
        }
        if let Some(existing) = attribute(attr, "style") {
            style.insert(0, existing.trim_end_matches(';').to_owned());
        }
        if !style.is_empty() {
            image.push(("style".into(), style.join(";")));
        }
        image.extend(key_values(
            borrow_pairs(attr).filter(|(name, _)| !matches!(*name, "width" | "height" | "style")),
            self.naming(),
        ));
        image.extend(pixels);
        let text = plain_text(children);
        let (tag, fallback) = match media_kind(&target.url) {
            MediaKind::Image => {
                if (!children.is_empty() || self.needs_alternative_text())
                    && attribute(attr, "alt").is_none()
                {
                    image.push(("alt".into(), text));
                }
                out.void("img", &image);
                return;
            }
            MediaKind::Other => {
                out.void("embed", &image);
                return;
            }
            MediaKind::Video => ("video", "Video"),
            MediaKind::Audio => ("audio", "Audio"),
        };
        image.push(("controls".into(), String::new()));
        out.open(tag, &image);
        out.open("a", &[("href".into(), self.url(&target.url))]);
        out.text(if children.is_empty() { fallback } else { &text });
        out.close("a");
        out.close(tag);
    }

    fn span(&mut self, attr: &Attr, children: &[Inline], out: &mut Markup) {
        if attr.identifier.is_empty()
            && attr.key_values.is_empty()
            && let [class] = attr.classes.as_slice()
            && matches!(
                class.as_str(),
                "csl-block" | "csl-left-margin" | "csl-right-inline" | "csl-indent"
            )
        {
            out.open("div", &[("class".into(), class.clone())]);
            self.inlines(children, out);
            out.close("div");
            return;
        }
        let mut tags = Vec::new();
        let mut classes = Vec::new();
        for class in &attr.classes {
            let takes_back = NO_FORMATTING.iter().any(|(name, _)| name == class);
            match class.as_str() {
                "mark" | "kbd" | "dfn" | "abbr" | "underline" | "smallcaps" => {
                    tags.push(match class.as_str() {
                        "underline" => "u",
                        name => name,
                    });
                    // The reference only keeps the classes after the first of these.
                    if tags.len() == 1 {
                        classes.clear();
                    }
                }
                _ if takes_back && tags.is_empty() => {}
                class => classes.push(class),
            }
        }
        // It also turns their order around.
        if !tags.is_empty() {
            classes.reverse();
        }
        let mut attributes = Attributes::new();
        push_identifier(&mut attributes, self.naming(), &attr.identifier);
        push_classes(&mut attributes, classes);
        let style: String = NO_FORMATTING
            .iter()
            .filter(|(name, _)| attr.classes.iter().any(|class| class == name))
            .map(|(_, style)| *style)
            .collect();
        let (others, own) = self.repeated.during(|| {
            key_values(
                (!style.is_empty())
                    .then_some(("style", style.as_str()))
                    .into_iter()
                    .chain(borrow_pairs(attr)),
                self.naming(),
            )
        });
        attributes.extend(others);
        if tags.is_empty() {
            tags.push("span");
        }
        for tag in &tags {
            let attributes = std::mem::take(&mut attributes);
            if *tag == "smallcaps" {
                let mut small_caps = vec![("class".into(), "smallcaps".into())];
                small_caps.extend(attributes);
                out.open("span", &small_caps);
            } else {
                out.open(tag, &attributes);
            }
        }
        self.inlines(children, out);
        for tag in tags.iter().rev() {
            out.close(if *tag == "smallcaps" { "span" } else { tag });
        }
        self.repeated.move_to_end(own);
    }

    fn note(&mut self, blocks: &[Block], out: &mut Markup) {
        // The notes outside have no place in the text of this one.
        let after_sections = std::mem::take(&mut self.has_notes_after_sections);
        let position = std::mem::replace(&mut self.note_position, BlockPosition::Document);
        self.note_outside_sections(blocks, out);
        self.note_position = position;
        self.has_notes_after_sections = after_sections;
    }

    fn note_outside_sections(&mut self, blocks: &[Block], out: &mut Markup) {
        let index = self.notes.len();
        let number = self.written_notes + index + 1;
        let prefix = self.fragment_prefix();
        let outer_link = std::mem::replace(&mut self.in_link, false);
        if let Some(content) = self.epub_note(number, blocks, out) {
            self.in_link = outer_link;
            self.notes.truncate(index);
            self.notes.push(content);
            return;
        }
        let mut content = Markup::default();
        // The reference forgets the identifier prefix in reveal.js.
        let reference = if self.slides == Some(SlideFormat::RevealJs) {
            format!("fnref{number}")
        } else {
            self.generated_identifier(format_args!("fnref{number}"))
        };
        let mut backlink = vec![
            ("href".into(), format!("#{prefix}{reference}")),
            ("class".into(), "footnote-back".into()),
        ];
        if self.html5 {
            backlink.push(("role".into(), "doc-backlink".into()));
        }
        let mut link = Markup::default();
        link.open("a", &backlink);
        link.text("↩\u{fe0e}");
        link.close("a");
        match blocks.split_last() {
            None => {}
            Some((last @ (Block::Para(inlines) | Block::Plain(inlines)), rest))
                if !(self.in_slide && rest.iter().any(is_pause)) =>
            {
                self.blocks(rest, &mut content);
                if !content.is_empty() {
                    content.newline();
                }
                let paragraph = matches!(last, Block::Para(_));
                if paragraph {
                    content.open("p", &[]);
                }
                self.inlines(inlines, &mut content);
                content.append(link);
                if paragraph {
                    content.close("p");
                }
            }
            Some(_) => {
                self.blocks(blocks, &mut content);
                if blocks.iter().any(|block| !self.is_omitted(block)) {
                    content.newline();
                }
                content.append(link);
            }
        }
        self.in_link = outer_link;
        // The reference numbers a note inside a note like its container, and
        // the container's text then replaces it.
        self.notes.truncate(index);
        self.notes.push(content);

        let mut attributes = vec![
            (
                "href".into(),
                format!(
                    "#{prefix}{}",
                    self.generated_identifier(format_args!("fn{number}"))
                ),
            ),
            ("class".into(), "footnote-ref".into()),
            (
                "id".into(),
                self.generated_identifier(format_args!("fnref{number}")),
            ),
        ];
        if self.html5 {
            attributes.push(("role".into(), "doc-noteref".into()));
        }
        out.open("a", &attributes);
        out.open("sup", &[]);
        out.text(&number.to_string());
        out.close("sup");
        out.close("a");
    }

    pub(super) fn has_notes_after_blocks(&self) -> bool {
        self.note_position == BlockPosition::Block
    }

    /// Put the notes left at the end of a page below the text.
    pub fn append_footnotes(&mut self, out: &mut Markup) {
        // What is left is outside of every section.
        if self.note_position == BlockPosition::Section {
            self.note_position = BlockPosition::Document;
        }
        let mut footnotes = Markup::default();
        if self.footnotes(&mut footnotes) {
            out.newline();
            out.append(footnotes);
        }
    }

    /// The class and identifier of the next place with notes.
    pub(super) fn note_place(&mut self) -> (&'static str, String) {
        self.note_places += 1;
        let identifier = match self.note_places {
            1 => self.generated_identifier("footnotes"),
            place => self.generated_identifier(format_args!("footnotes-{place}")),
        };
        let identifier = format!("{}{identifier}", self.note_place_prefix);
        let class = match self.note_position {
            BlockPosition::Block => "footnotes footnotes-end-of-block",
            BlockPosition::Section => "footnotes footnotes-end-of-section",
            BlockPosition::Document => "footnotes footnotes-end-of-document",
        };
        (class, identifier)
    }

    /// The notes collected so far. Returns whether there were any.
    pub fn footnotes(&mut self, out: &mut Markup) -> bool {
        if self.notes.is_empty() {
            return false;
        }
        let position = self.note_position;
        let mut notes = std::mem::take(&mut self.notes);
        let start = self.written_notes + 1;
        self.written_notes += notes.len();
        if self.epub_footnotes(start, &mut notes, out) {
            return true;
        }
        let (mut class, identifier) = self.note_place();
        if self.slides.is_some() && !self.html5 {
            class = "footnotes slide";
        }
        let is_aside = self.html5 && position != BlockPosition::Document;
        let mut attributes = Attributes::new();
        if self.html5 {
            attributes.push(("id".into(), identifier));
        }
        attributes.push(("class".into(), class.into()));
        if self.html5 {
            let role = if is_aside {
                "doc-footnote"
            } else {
                "doc-endnotes"
            };
            attributes.push(("role".into(), role.into()));
        }
        if let Some(identifier) = self.heading_identifier.take() {
            attributes.push(("id".into(), identifier));
        }
        let tag = if is_aside {
            "aside"
        } else {
            self.section_tag()
        };
        out.open(tag, &attributes);
        out.newline();
        if position != BlockPosition::Block {
            out.void("hr", &[]);
            out.newline();
        }
        let first = (start > 1).then(|| ("start".into(), start.to_string()));
        out.open("ol", &first.into_iter().collect::<Attributes>());
        for (index, note) in notes.into_iter().enumerate() {
            out.newline();
            let id = self.generated_identifier(format_args!("fn{}", start + index));
            out.open("li", &[("id".into(), id)]);
            out.append(note);
            out.close("li");
        }
        out.newline();
        out.close("ol");
        out.newline();
        out.close(tag);
        true
    }

    fn math(&mut self, source: &str, kind: MathType, out: &mut Markup) {
        self.has_math = true;
        let options = self.options;
        let method = options.math_method.as_ref().unwrap_or(&MathMethod::MathML);
        super::math_output::render(self, source, kind, method, out);
    }

    pub(super) fn cell_style(&self, attr: &Attr, align: Option<&str>) -> Attributes {
        let mut attributes = identifier_and_classes(attr, self.naming());
        let Some(align) = align else {
            attributes.extend(key_values(borrow_pairs(attr), self.naming()));
            return attributes;
        };
        let style;
        let (name, value) = if self.html5 {
            let existing = attribute(attr, "style").unwrap_or_default();
            style = merge_style(existing, "text-align", align);
            ("style", style.as_str())
        } else {
            ("align", align)
        };
        // It takes the place of the attribute with this name, if there is one.
        let place = attr.key_values.iter().position(|(key, _)| key == name);
        let leading = place.is_none().then_some((name, value));
        let others = borrow_pairs(attr).enumerate().map(|(at, pair)| {
            if place == Some(at) {
                (name, value)
            } else {
                pair
            }
        });
        attributes.extend(key_values(leading.into_iter().chain(others), self.naming()));
        attributes
    }
}

fn is_html4_heading_attribute(name: &str) -> bool {
    matches!(
        name,
        "lang"
            | "dir"
            | "title"
            | "style"
            | "align"
            | "onclick"
            | "ondblclick"
            | "onmousedown"
            | "onmouseup"
            | "onmouseover"
            | "onmousemove"
            | "onmouseout"
            | "onkeypress"
            | "onkeydown"
            | "onkeyup"
    )
}

fn is_wrapper(attr: &Attr, children: usize) -> bool {
    children == 1 && attribute(attr, "wrapper") == Some("1")
}

trait Item {
    fn block(&self) -> Option<&Block>;
    fn div(&self) -> Option<&Attr>;
    /// Whether the items after this one are in the section that it heads.
    fn is_heading(&self) -> bool {
        false
    }
    /// See [`Flow::leading_level`].
    fn leading_level(&self) -> Option<i64> {
        None
    }
    fn ends_section(&self) -> bool {
        false
    }
    fn is_place_for_notes(&self) -> bool {
        false
    }
}

impl Item for Block {
    fn block(&self) -> Option<&Block> {
        Some(self)
    }

    fn div(&self) -> Option<&Attr> {
        match self {
            Self::Div(attr, _) => Some(attr),
            _ => None,
        }
    }
}

impl Item for Flow<'_> {
    fn block(&self) -> Option<&Block> {
        match self {
            Flow::Block(block) => Some(block),
            _ => None,
        }
    }

    fn div(&self) -> Option<&Attr> {
        match self {
            Flow::Div(attr, _) => Some(attr),
            _ => None,
        }
    }

    fn is_heading(&self) -> bool {
        matches!(self, Flow::Heading(_))
    }

    fn leading_level(&self) -> Option<i64> {
        Flow::leading_level(self)
    }

    fn ends_section(&self) -> bool {
        matches!(self, Flow::SectionEnd)
    }

    fn is_place_for_notes(&self) -> bool {
        matches!(self, Flow::SectionNotes(_))
    }
}

/// The headings without an element whose sections are open, outermost first.
#[derive(Default)]
struct OpenHeadings<'h, 'a>(Vec<&'h Heading<'a>>);

impl OpenHeadings<'_, '_> {
    /// End the sections that an item of this level does not belong to, and
    /// tell whether there were any.
    fn close_from(&mut self, level: i64) -> bool {
        let outer = self.0.partition_point(|heading| heading.level < level);
        let closes = outer < self.0.len();
        self.0.truncate(outer);
        closes
    }

    /// End the section whose heading came out of a Div.
    fn close_merged(&mut self) {
        let merged = self.0.iter().rposition(|heading| heading.merged);
        self.0.truncate(merged.unwrap_or(self.0.len()));
    }
}

/// Where sections end among items, as the index of the item after them, with
/// the place for their notes. An item can be a section as a whole.
fn section_ends<'a>(
    flows: &[Flow<'_>],
    is_section: impl Fn(&Flow<'_>) -> bool,
) -> Vec<(usize, Flow<'a>)> {
    let mut ends = Vec::new();
    let mut open = OpenHeadings::default();
    for (index, flow) in flows.iter().enumerate() {
        if let Some(level) = flow.leading_level()
            && open.close_from(level)
        {
            ends.push((index, Flow::SectionNotes(level)));
        }
        match flow {
            Flow::Heading(heading) => open.0.push(heading),
            Flow::SectionEnd => {
                open.close_merged();
                ends.push((index + 1, Flow::SectionNotes(i64::MAX)));
            }
            _ if is_section(flow) => ends.push((index + 1, Flow::SectionNotes(i64::MAX))),
            _ => {}
        }
    }
    if !open.0.is_empty() {
        ends.push((flows.len(), Flow::SectionNotes(i64::MIN)));
    }
    ends
}

fn number_pair<'h>(heading: &'h Heading<'_>) -> impl Iterator<Item = (&'h str, &'h str)> {
    // A number that the heading has itself is the one to show.
    heading
        .number
        .as_deref()
        .filter(|_| attribute(heading.attr, "number").is_none())
        .map(|number| ("number", number))
        .into_iter()
}

pub(crate) fn heading_tag(level: i64) -> &'static str {
    match level {
        1 => "h1",
        2 => "h2",
        3 => "h3",
        4 => "h4",
        5 => "h5",
        6 => "h6",
        _ => "p",
    }
}

pub(super) fn attribute<'a>(attr: &'a Attr, name: &str) -> Option<&'a str> {
    attr.key_values
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// Whether a block claims to be a section.
pub(super) fn is_section(block: &Block) -> bool {
    matches!(block, Block::Div(attr, _) if has_section_class(attr))
}

pub(super) fn has_section_class(attr: &Attr) -> bool {
    attr.classes.iter().any(|class| class == "section")
}

/// The three-dot paragraph that pauses a slide.
fn is_pause(block: &Block) -> bool {
    matches!(block, Block::Para(inlines) if matches!(
        inlines.as_slice(),
        [Inline::Str(a), Inline::Space, Inline::Str(b), Inline::Space, Inline::Str(c)]
            if a == "." && b == "." && c == "."
    ))
}

/// Split a task list item into its state and label.
fn task_item(item: &[Block]) -> Option<(bool, &[Inline])> {
    let (Block::Plain(inlines) | Block::Para(inlines)) = item.first()? else {
        return None;
    };
    let (Inline::Str(marker), rest) = inlines.split_first()? else {
        return None;
    };
    let checked = match marker.as_str() {
        "☐" => false,
        "☒" => true,
        _ => return None,
    };
    match rest {
        [] => Some((checked, rest)),
        [Inline::Space, label @ ..] => Some((checked, label)),
        _ => None,
    }
}

/// The classes with which a citation style takes formatting back, in the order
/// in which the reference writes their styles.
const NO_FORMATTING: [(&str, &str); 3] = [
    ("csl-no-emph", "font-style:normal;"),
    ("csl-no-strong", "font-weight:normal;"),
    ("csl-no-smallcaps", "font-variant:normal;"),
];

/// Whether a figure's only image already says what the caption says.
fn image_repeats_caption(blocks: &[Block], caption: &[Block]) -> bool {
    let [Block::Plain(inlines)] = blocks else {
        return false;
    };
    let [Inline::Image(attr, children, _)] = inlines.as_slice() else {
        return false;
    };
    let text = attribute(attr, "alt").map_or_else(|| plain_text(children), str::to_owned);
    stringify_blocks(caption) == text
}

pub(super) fn plain_text(inlines: &[Inline]) -> String {
    let mut text = String::new();
    push_plain_text(inlines, &mut text);
    text
}

fn push_plain_text(inlines: &[Inline], text: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(value) | Inline::Code(_, value) | Inline::Math(_, value) => {
                text.push_str(value);
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => text.push(' '),
            Inline::Quoted(kind, children) => {
                let (open, close) = match kind {
                    QuoteType::SingleQuote => ('‘', '’'),
                    QuoteType::DoubleQuote => ('“', '”'),
                };
                text.push(open);
                push_plain_text(children, text);
                text.push(close);
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Cite(_, children) => push_plain_text(children, text),
            Inline::Note(_) | Inline::RawInline(..) => {}
        }
    }
}

enum MediaKind {
    Image,
    Video,
    Audio,
    Other,
}

/// How a link target is embedded, judged by its MIME type or extension.
/// Unknown extensions count as images. A target that is not a URI reference
/// is judged as a whole, with its query and fragment.
fn media_kind(url: &str) -> MediaKind {
    if let Some(mime) = url.strip_prefix("data:") {
        return match mime.split('/').next() {
            Some("video") => MediaKind::Video,
            Some("audio") => MediaKind::Audio,
            Some("image") => MediaKind::Image,
            _ => MediaKind::Other,
        };
    }
    let path = if is_uri_reference(url) {
        let path = url.split(['?', '#']).next().unwrap_or_default();
        match path.split_once("//") {
            Some((before, rest)) if before.is_empty() || before.ends_with(':') => {
                rest.find('/').map_or("", |slash| &rest[slash..])
            }
            _ => path,
        }
    } else {
        url
    };
    match folio_core::media_types::parts_of_name(path.strip_suffix(".gz").unwrap_or(path)) {
        Some(("video", _)) => MediaKind::Video,
        Some(("audio", _)) => MediaKind::Audio,
        Some(("image", _)) | None => MediaKind::Image,
        Some(_) => MediaKind::Other,
    }
}

/// Whether an address is a valid URI with a registered scheme. Pandoc takes
/// others for the names of files. Letters of any language may stand in one.
pub(crate) fn is_registered_uri(address: &str) -> bool {
    address
        .split_once(':')
        .is_some_and(|(scheme, _)| crate::creole::uri::is_registered_scheme(scheme))
        && is_uri_reference(&address.replace(|ch: char| !ch.is_ascii(), "-"))
}

/// Whether the text is a URI reference by the grammar of RFC 3986.
pub(crate) fn is_uri_reference(text: &str) -> bool {
    let bytes = text.as_bytes();
    let characters_fit = bytes.iter().enumerate().all(|(at, byte)| match byte {
        b'%' => bytes.len() > at + 2 && bytes[at + 1..at + 3].iter().all(u8::is_ascii_hexdigit),
        _ => byte.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=".contains(byte),
    });
    if !characters_fit {
        return false;
    }
    let (rest, fragment) = text.split_once('#').unwrap_or((text, ""));
    let (hierarchy, query) = rest.split_once('?').unwrap_or((rest, ""));
    if fragment.contains(['#', '[', ']']) || query.contains(['[', ']']) {
        return false;
    }
    let first_segment = hierarchy.split('/').next().unwrap_or_default();
    let hierarchy = match first_segment.split_once(':') {
        Some((scheme, _)) => {
            if !scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
                || !scheme
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "+-.".contains(ch))
            {
                return false;
            }
            &hierarchy[scheme.len() + 1..]
        }
        None => hierarchy,
    };
    let Some(rest) = hierarchy.strip_prefix("//") else {
        return !hierarchy.contains(['[', ']']);
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let port = match host.strip_prefix('[') {
        Some(literal) => match literal.split_once(']') {
            Some((_, port)) => port,
            None => return false,
        },
        None => host.find(':').map_or("", |colon| &host[colon..]),
    };
    !path.contains(['[', ']'])
        && (port.is_empty()
            || port
                .strip_prefix(':')
                .is_some_and(|digits| digits.bytes().all(|byte| byte.is_ascii_digit())))
}

/// Whether raw TeX refers to an equation, which MathJax can resolve.
pub(crate) fn is_equation_reference(format: &str, source: &str) -> bool {
    matches!(format.to_ascii_lowercase().as_str(), "tex" | "latex")
        && (source.starts_with("\\ref{") || source.starts_with("\\eqref{"))
}

/// Whether raw TeX is a math environment, which is rendered as display math.
/// Pandoc takes these names only, and drops `math` or `flalign` as other TeX.
pub(crate) fn is_math_environment(format: &str, source: &str) -> bool {
    matches!(format.to_ascii_lowercase().as_str(), "tex" | "latex")
        && source
            .strip_prefix("\\begin{")
            .and_then(|rest| rest.split_once('}'))
            .is_some_and(|(name, _)| {
                matches!(
                    name.strip_suffix('*').unwrap_or(name),
                    "align" | "alignat" | "eqnarray" | "equation" | "gather" | "multline"
                ) || matches!(
                    name,
                    "alignedat"
                        | "aligned"
                        | "array"
                        | "bmatrix"
                        | "Bmatrix"
                        | "cases"
                        | "CD"
                        | "gathered"
                        | "matrix"
                        | "pmatrix"
                        | "smallmatrix"
                        | "split"
                        | "subarray"
                        | "vmatrix"
                        | "Vmatrix"
                )
            })
}

#[cfg(test)]
mod tests {
    use super::{MediaKind, is_math_environment, media_kind};
    use crate::html::flow::{FlowBuilder, Source};
    use folio_core::model::{Attr, Block};

    #[test]
    fn ends_of_many_sections_take_linear_time() {
        let limit = std::time::Duration::from_secs(1);
        crate::linear_time::assert_linear("section ends", 50_000, limit, |size| {
            let blocks = (0..size)
                .map(|i| Block::Header((i % 6) as i64, Attr::empty(), Vec::new()))
                .collect::<Vec<_>>();
            let flows = FlowBuilder::new(i64::MIN)
                .build(blocks.iter().map(Source::Block))
                .unwrap();
            // One heading in six starts over, and the last one ends at the end.
            let ends = super::section_ends(&flows, |flow| flow.is_section());
            assert_eq!(ends.len(), size.div_ceil(6));
        });
    }

    #[test]
    fn math_environments_are_those_of_pandoc() {
        // Each name was checked against Pandoc 3.14.
        let is_math = |name: &str| {
            is_math_environment("latex", &format!("\\begin{{{name}}}z\\end{{{name}}}"))
        };
        for name in [
            "align", "align*", "cases", "matrix", "aligned", "split", "CD",
        ] {
            assert!(is_math(name), "{name}");
        }
        for name in [
            "math",
            "displaymath",
            "flalign",
            "dmath",
            "cases*",
            "tabular",
        ] {
            assert!(!is_math(name), "{name}");
        }
    }

    #[test]
    fn fragment_targets_with_leading_ascii_whitespace_use_path_media_types() {
        assert!(matches!(media_kind("#.b"), MediaKind::Image));
        assert!(matches!(media_kind("\n#b"), MediaKind::Image));
        assert!(matches!(media_kind("\n#.b\n"), MediaKind::Image));
        assert!(matches!(media_kind("../\n#.b"), MediaKind::Other));
        assert!(matches!(media_kind("\n#.png"), MediaKind::Image));
        assert!(matches!(media_kind("\n#.txt"), MediaKind::Other));
        assert!(matches!(media_kind("\n#.mp3"), MediaKind::Audio));
        assert!(matches!(media_kind("\n#.mp4"), MediaKind::Video));
        for target in ["\n#.b", " #.b", "\t#.b", "\r#.b", "\x0b#.b", "\x0c#.b"] {
            assert!(matches!(media_kind(target), MediaKind::Other), "{target:?}");
        }
        // Each line was checked against Pandoc 3.14.
        for target in [
            "a b.png#b.pdf",
            "a%zz.png#b.pdf",
            "a.png#b#c.pdf",
            "1a:b.png#b.pdf",
            "a.xyz",
            "http://h:x/a.png#b.pdf",
            "http://[x/a.png#b.pdf",
            "a.png?q[.pdf",
            " http://h.pdf",
        ] {
            assert!(matches!(media_kind(target), MediaKind::Other), "{target:?}");
        }
        for target in [
            "\na.pdf#x",
            "a%20.png#b.pdf",
            "http://h.pdf",
            "//h/a.png#b.pdf",
            "a'(.png#b.pdf",
            "x:a.png#b.pdf",
        ] {
            assert!(matches!(media_kind(target), MediaKind::Image), "{target:?}");
        }
    }
}
