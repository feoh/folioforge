//! Rendering of document blocks and inlines as HTML.

use super::attributes::{
    Dimension, Naming, attributes, borrow_pairs, dimension, identifier_and_classes, key_values,
    merge_style, push_classes, push_identifier,
};
use super::flow::{Flow, Heading, Section};
use super::markup::{Attributes, Markup};
use super::output_identifier;
use crate::registry::{BlockPosition, CaptionPosition, FormatError, FormatOptions, MathMethod};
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
    /// Put before every identifier.
    pub identifier_prefix: String,
    /// Whether lists here are revealed one item at a time.
    pub incremental: bool,
    /// Whether the slides being rendered already share a reveal.js stack.
    pub in_slide_stack: bool,
    pub has_highlight: bool,
    pub has_math: bool,
    /// Whether a quotation was marked up as an element.
    pub has_q_tags: bool,
    /// The entry spacing of the last bibliography, once there was one.
    pub bibliography: Option<Option<i64>>,
    pub error: Option<FormatError>,
    /// The book this page is part of.
    pub book: Option<super::book::Book<'a>>,
    pub(super) code_blocks: usize,
    notes: Vec<Markup>,
    /// Notes that are written already, and in how many places.
    pub(super) written_notes: usize,
    note_places: usize,
    /// Put before the identifier of the next place with notes.
    pub(super) note_place_prefix: &'static str,
    /// Where notes go in what is being rendered.
    note_position: BlockPosition,
    /// The level of the section a heading without an element started.
    open_level: Option<i64>,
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
    ) -> Self {
        Self {
            format,
            html5,
            slides,
            slide_level: 0,
            options,
            identifier_prefix: options.identifier_prefix.clone(),
            incremental: options.incremental.unwrap_or(false),
            in_slide_stack: false,
            has_highlight: false,
            has_math: false,
            has_q_tags: false,
            bibliography: None,
            error: None,
            book: None,
            code_blocks: 0,
            notes: Vec::new(),
            written_notes: 0,
            note_places: 0,
            note_place_prefix: "",
            note_position: options.markup.reference_location,
            open_level: None,
            heading_identifier: None,
            in_link: false,
            in_citation: false,
            in_bibliography_entry: false,
        }
    }

    pub(super) fn fail(&mut self, message: impl Into<String>) {
        self.error
            .get_or_insert_with(|| FormatError::new(self.format, message));
    }

    pub fn flows(&mut self, flows: &[Flow<'_>], out: &mut Markup) {
        self.flows_spaced(flows, Spacing::Lines, out);
    }

    fn flows_spaced(&mut self, flows: &[Flow<'_>], spacing: Spacing, out: &mut Markup) {
        let mut items = Vec::with_capacity(flows.len());
        for (index, flow) in flows.iter().enumerate() {
            if matches!(flow, Flow::SectionEnd) {
                continue;
            }
            items.push(flow);
            if let Flow::Heading(heading) = flow
                && self.is_section_blank(heading.level, &flows[index + 1..])
            {
                items.push(&Flow::Empty);
            }
        }
        self.join(&items, spacing, out, |renderer, flow, out| {
            if let Flow::Heading(heading) = flow
                && renderer.note_position == BlockPosition::Section
            {
                let level = renderer.open_level.replace(heading.level);
                if level.is_some_and(|level| level >= heading.level) && renderer.footnotes(out) {
                    out.newline();
                }
            }
            // Only blocks that are not inside another have their notes there.
            let position = renderer.note_position;
            if matches!(flow, Flow::Block(_) | Flow::Div(..)) {
                renderer.note_position = BlockPosition::Document;
            }
            renderer.flow(flow, out);
            renderer.note_position = position;
            if position == BlockPosition::Block {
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
        item.block().is_some_and(|block| self.is_omitted(block))
            || item.div().is_some_and(|attr| self.drops_notes(attr))
    }

    fn flow(&mut self, flow: &Flow<'_>, out: &mut Markup) {
        match flow {
            Flow::Empty | Flow::SectionEnd => {}
            Flow::Block(block) => self.block(block, out),
            Flow::Heading(heading) => {
                let mut attributes = self.heading_attributes(heading);
                push_identifier(&mut attributes, self.naming(), heading.identifier);
                self.heading(heading, heading_tag(heading.level), attributes, out);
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
            &blocks.iter().collect::<Vec<_>>(),
            spacing,
            out,
            |renderer, block, out| renderer.block(block, out),
        );
    }

    /// Render items one per line. On slides, each part after a pause gets a
    /// container that is revealed separately.
    fn join<T: Item>(
        &mut self,
        items: &[&T],
        spacing: Spacing,
        out: &mut Markup,
        mut render: impl FnMut(&mut Self, &T, &mut Markup),
    ) {
        let mut first = true;
        let mut separate = |out: &mut Markup| {
            if !std::mem::take(&mut first) && spacing == Spacing::Lines {
                out.newline();
            }
        };
        let has_pauses = self.slides.is_some();
        for (index, part) in items
            .split(|item| has_pauses && item.block().is_some_and(is_pause))
            .enumerate()
        {
            if part.is_empty() {
                continue;
            }
            if index == 0 {
                for item in part {
                    if self.is_hidden(*item) {
                        self.discard(*item, &mut render);
                    } else {
                        separate(out);
                        render(self, item, out);
                    }
                }
                continue;
            }
            separate(out);
            let class = self.slides.map_or("", SlideFormat::pause_class);
            out.open("div", &[("class".into(), class.into())]);
            for item in part {
                if self.is_hidden(*item) {
                    self.discard(*item, &mut render);
                } else {
                    out.newline();
                    render(self, item, out);
                }
            }
            out.newline();
            out.close("div");
        }
    }

    /// Pass over an item that is not shown. Speaker notes can have footnotes
    /// and code, which still count for the rest of the page.
    fn discard<T: Item>(&mut self, item: &T, render: &mut impl FnMut(&mut Self, &T, &mut Markup)) {
        if item.div().is_some_and(|attr| self.drops_notes(attr)) {
            render(self, item, &mut Markup::default());
        }
    }

    /// Whether a block leaves no trace, not even an empty line.
    fn is_omitted(&self, block: &Block) -> bool {
        match block {
            Block::Para(_) if self.options.has_extension("empty_paragraphs", false) => false,
            Block::Para(inlines) | Block::Plain(inlines) => inlines.iter().all(|inline| {
                matches!(inline, Inline::RawInline(format, source)
                    if !self.accepts_raw(format) && !is_math_environment(format, source))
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
                    number: None,
                    merged: false,
                };
                let mut attributes = Attributes::new();
                push_identifier(&mut attributes, self.naming(), &attr.identifier);
                attributes.extend(self.heading_attributes(&heading));
                self.heading(&heading, heading_tag(*level), attributes, out);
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
                                    number: None,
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
                            return;
                        }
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
                    renderer.blocks_spaced(blocks, spacing, out);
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
            number: None,
            merged: true,
        };
        let mut attributes = Attributes::new();
        push_identifier(&mut attributes, self.naming(), &attr.identifier);
        attributes.extend(self.heading_attributes(&heading));
        if attr.identifier.is_empty() {
            push_identifier(&mut attributes, self.naming(), identifier);
        }
        self.heading(&heading, heading_tag(level), attributes, out);
    }

    /// Heading attributes apart from the identifier, whose place depends on
    /// where the heading stands.
    fn heading_attributes(&self, heading: &Heading<'_>) -> Attributes {
        let mut attributes = Attributes::new();
        let deep = (heading.level > 6).then_some("heading");
        push_classes(
            &mut attributes,
            deep.into_iter()
                .chain(heading.attr.classes.iter().map(String::as_str)),
        );
        if self.html5 {
            attributes.extend(key_values(
                number_pair(heading).chain(borrow_pairs(heading.attr)),
                true,
            ));
        } else {
            attributes.extend(key_values(
                borrow_pairs(heading.attr).filter(|(name, _)| is_html4_heading_attribute(name)),
                false,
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
        if let Some(number) = heading.number.as_ref().filter(|_| !hides_number) {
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
        // The role belongs to the section.
        attributes.extend(
            self.heading_attributes(&section.heading)
                .into_iter()
                .filter(|(name, _)| !is_role(name)),
        );
        self.heading(&section.heading, tag, attributes, out);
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
        let classes = kinds
            .iter()
            .copied()
            .chain(heading.classes.iter().map(String::as_str))
            .chain(
                div.classes
                    .iter()
                    .map(String::as_str)
                    .filter(|class| *class != "section"),
            );
        push_classes(&mut attributes, classes);
        let mut pairs = borrow_pairs(div)
            .filter(|(name, _)| attribute(heading, name).is_none())
            .chain(number_pair(&section.heading).filter(|_| !self.omits_directives()))
            .chain(self.heading_pairs(heading))
            .collect::<Vec<_>>();
        pairs.sort_by_key(|(name, _)| !is_role(name));
        attributes.extend(key_values(pairs, self.html5));
        attributes
    }

    /// Attributes a section takes over from its heading. In EPUB 3 its role in
    /// the book comes first.
    fn heading_pairs<'h>(&self, heading: &'h Attr) -> Vec<(&'h str, &'h str)> {
        let mut pairs = borrow_pairs(heading).collect::<Vec<_>>();
        pairs.sort_by_key(|(name, _)| !is_role(name));
        pairs
    }

    pub(crate) fn section_tag(&self) -> &'static str {
        if self.html5 { "section" } else { "div" }
    }

    fn section(&mut self, section: &Section<'_>, out: &mut Markup) {
        let level = format!("level{}", section.heading.level);
        let has_role = section
            .heading
            .attr
            .key_values
            .iter()
            .any(|(name, _)| name == "role");
        let kinds: &[&str] =
            if has_role && (self.slides.is_some() || matches!(self.format, "html" | "html4")) {
                &[]
            } else {
                match (section.flat, self.html5) {
                    (true, _) => &[],
                    (false, true) => &[&level],
                    (false, false) => &["section", &level],
                }
            };
        let attributes = self.section_attributes(section, kinds);
        let tag = self.section_tag();
        out.open(tag, &attributes);
        out.newline();
        self.section_heading(section, heading_tag(section.heading.level), out);
        self.block_notes(out);
        self.lines_after(&section.children, out);
        self.section_notes(out);
        out.newline();
        out.close(tag);
    }

    /// Render items that follow something already on the current line.
    pub(crate) fn lines_after(&mut self, flows: &[Flow<'_>], out: &mut Markup) {
        if !flows.is_empty() {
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
        let mut own = identifier_and_classes(attr, self.naming());
        own.extend(key_values(
            borrow_pairs(attr).filter(|(name, _)| *name != "wrapper"),
            self.html5,
        ));
        let is_element = !matches!(child.block(), Some(Block::Plain(_) | Block::RawBlock(..)));
        let mut element = if is_element {
            Markup::with_first_element(own)
        } else {
            Markup::default()
        };
        render(self, child, &mut element);
        out.append(element);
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
        if classes.is_empty()
            && !attr.classes.is_empty()
            && !is_section
            && attr.identifier.is_empty()
            && attr.key_values.is_empty()
        {
            content(self, spacing, out);
            self.incremental = outer;
            self.in_bibliography_entry = outer_entry;
            return;
        }
        let mut attributes = Attributes::new();
        push_identifier(&mut attributes, self.naming(), &attr.identifier);
        push_classes(&mut attributes, classes);
        let width = attr
            .key_values
            .iter()
            .find(|(name, _)| has_class("column") && name == "width")
            .map(|(_, width)| format!("width:{width};"));
        // Only the stylesheet of an EPUB 2 page uses the spacing.
        let is_epub2 = self
            .book
            .as_ref()
            .is_some_and(|book| matches!(book.notes, super::book::BookNotes::Epub2));
        let computed = [
            width.as_deref().map(|style| ("style", style)),
            (self.html5 && (attr.identifier == "refs" || has_class("csl-bib-body")))
                .then_some(("role", "list")),
            (self.html5 && has_class("csl-entry")).then_some(("role", "listitem")),
            (notes == Some(crate::slides::SpeakerNotes::Div)).then_some(("role", "note")),
        ];
        // EPUB2 omits the internal wrapper marker even when its Div remains a container.
        attributes.extend(key_values(
            borrow_pairs(attr)
                .filter(|(name, _)| width.is_none() || *name != "width")
                .filter(|(name, _)| !is_epub2 || !matches!(*name, "entry-spacing" | "wrapper"))
                .chain(computed.into_iter().flatten()),
            self.html5,
        ));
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
        if !above {
            self.blocks(blocks, out);
            out.newline();
        }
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
        if above {
            self.blocks(blocks, out);
            out.newline();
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
            out.open("span", &attributes(attr, self.naming()));
            self.inlines(children, out);
            out.close("span");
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
        link.extend(attributes(attr, self.naming()));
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
    }

    pub(super) fn naming(&self) -> Naming<'_> {
        Naming {
            html5: self.html5,
            keeps_identifiers: self.keeps_identifiers(),
            prefix: &self.identifier_prefix,
        }
    }

    /// EPUB 2 pages get identifiers that the book has already made valid, and
    /// the ones made from titles stay as they are.
    pub(super) fn keeps_identifiers(&self) -> bool {
        self.html5 || self.omits_directives()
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
            self.html5,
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
        if children.is_empty() {
            out.text(fallback);
        } else {
            self.inlines(children, out);
        }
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
        let mut styles = Vec::new();
        let mut classes = Vec::new();
        for class in &attr.classes {
            match class.as_str() {
                "mark" | "kbd" | "dfn" | "abbr" | "underline" | "smallcaps" => {
                    tags.push(match class.as_str() {
                        "underline" => "u",
                        name => name,
                    });
                    // The reference only keeps the classes after these.
                    classes.clear();
                }
                "csl-no-emph" => styles.push("font-style:normal;"),
                "csl-no-strong" => styles.push("font-weight:normal;"),
                "csl-no-smallcaps" => styles.push("font-variant:normal;"),
                class => classes.push(class),
            }
        }
        let mut attributes = Attributes::new();
        push_identifier(&mut attributes, self.naming(), &attr.identifier);
        push_classes(&mut attributes, classes);
        let style = styles.concat();
        attributes.extend(key_values(
            (!style.is_empty())
                .then_some(("style", style.as_str()))
                .into_iter()
                .chain(
                    borrow_pairs(attr)
                        .filter(|(name, _)| !self.omits_directives() || *name != "wrapper"),
                ),
            self.html5,
        ));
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
    }

    fn note(&mut self, blocks: &[Block], out: &mut Markup) {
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
                if !(self.slides.is_some() && rest.iter().any(is_pause)) =>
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
                content.newline();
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
        if self.note_position == BlockPosition::Section && self.slides.is_some() {
            return;
        }
        if self.note_position == BlockPosition::Section && self.open_level.is_none() {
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
            attributes.extend(key_values(borrow_pairs(attr), self.html5));
            return attributes;
        };
        if !self.html5 {
            attributes.push(("align".into(), align.into()));
            attributes.extend(key_values(
                borrow_pairs(attr).filter(|(name, _)| *name != "align"),
                false,
            ));
            return attributes;
        }
        let style = merge_style(
            attribute(attr, "style").unwrap_or_default(),
            "text-align",
            align,
        );
        let leading = attribute(attr, "style")
            .is_none()
            .then_some(("style", style.as_str()));
        attributes.extend(key_values(
            leading
                .into_iter()
                .chain(borrow_pairs(attr).map(|(name, value)| match name {
                    "style" => (name, style.as_str()),
                    _ => (name, value),
                })),
            true,
        ));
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

fn is_role(name: &str) -> bool {
    matches!(name, "role" | "epub:type")
}

fn is_wrapper(attr: &Attr, children: usize) -> bool {
    children == 1 && attribute(attr, "wrapper") == Some("1")
}

trait Item {
    fn block(&self) -> Option<&Block>;
    fn div(&self) -> Option<&Attr>;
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
}

fn number_pair<'h>(heading: &'h Heading<'_>) -> impl Iterator<Item = (&'h str, &'h str)> {
    heading
        .number
        .as_deref()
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

/// Whether a figure's only image already says what the caption says.
fn image_repeats_caption(blocks: &[Block], caption: &[Block]) -> bool {
    let [Block::Plain(inlines)] = blocks else {
        return false;
    };
    let [Inline::Image(attr, children, _)] = inlines.as_slice() else {
        return false;
    };
    let caption = caption
        .iter()
        .map(|block| match block {
            Block::Plain(inlines) | Block::Para(inlines) => Some(plain_text(inlines)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>();
    let text = attribute(attr, "alt").map_or_else(|| plain_text(children), str::to_owned);
    caption.is_some_and(|caption| caption.join("\n\n") == text)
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

/// Extensions that Pandoc 3.14 embeds as something else than an image, observed
/// by probing it with every three-character extension and the common longer
/// ones. Each table is sorted.
#[rustfmt::skip]
const VIDEO_EXTENSIONS: &[&str] = &[
    "3g2", "3gp", "3gpp", "asf", "asx", "avi", "dif", "dl",
    "dv", "dvb", "f4v", "fli", "flv", "fvt", "gl", "jpgm",
    "jpm", "lsf", "lsx", "m1v", "m2v", "m4u", "m4v", "mj2",
    "mjp2", "mk3d", "mks", "mkv", "mng", "mov", "movie", "mp4",
    "mpe", "mpeg", "mpg", "mpg4", "mxu", "ogv", "pyv", "qt",
    "smv", "uvh", "uvm", "uvp", "uvs", "uvu", "uvv", "uvvh",
    "uvvm", "uvvp", "uvvs", "uvvu", "uvvv", "viv", "vob", "webm",
    "wm", "wmv", "wmx", "wvx",
];
#[rustfmt::skip]
const AUDIO_EXTENSIONS: &[&str] = &[
    "aac", "adp", "aif", "aifc", "aiff", "au", "caf", "dra",
    "dts", "dtshd", "ecelp4800", "ecelp7470", "ecelp9600", "eol", "flac", "gsm",
    "kar", "lvp", "m2a", "m3a", "m4a", "mid", "midi", "mka",
    "mp2", "mp3", "mpga", "oga", "ogg", "opus", "pls", "pya",
    "ra", "ram", "rip", "rm", "rmi", "rmp", "s3m", "sd2",
    "sid", "sil", "snd", "spx", "uva", "uvva", "wav", "wax",
    "wma", "xm",
];
#[rustfmt::skip]
const OTHER_EXTENSIONS: &[&str] = &[
    "123", "323", "3dml", "7z", "aab", "aam", "aas", "abw",
    "ac", "acc", "ace", "acu", "acutc", "aep", "afm", "afp",
    "ahead", "ai", "air", "ait", "alc", "ami", "apk", "appcache",
    "apr", "arc", "asc", "asm", "asn", "aso", "atc", "atom",
    "atomcat", "atomsvc", "atx", "aw", "azf", "azs", "azw", "b",
    "bak", "bat", "bcpio", "bdf", "bdm", "bed", "bh2", "bib",
    "bin", "blb", "bmi", "boo", "box", "boz", "bpk", "bsd",
    "bz", "bz2", "c", "c++", "c11amc", "c11amz", "c3d", "c4d",
    "c4f", "c4g", "c4p", "c4u", "cab", "cac", "cap", "car",
    "cat", "cb7", "cba", "cbr", "cbt", "cbz", "cc", "cco",
    "cct", "ccxml", "cdbcmsg", "cdf", "cdkey", "cdmia", "cdmic", "cdmid",
    "cdmio", "cdmiq", "cdx", "cdxml", "cdy", "cef", "cer", "cfs",
    "chm", "chrt", "cif", "cii", "cil", "cla", "class", "clkk",
    "clkp", "clkt", "clkw", "clkx", "clp", "cls", "cmc", "cml",
    "cmp", "cod", "com", "conf", "cpa", "cpio", "cpp", "crd",
    "crl", "crt", "cryptonote", "csf", "csh", "csm", "csp", "css",
    "cst", "csv", "ctx", "cu", "cub", "curl", "cww", "cxf",
    "cxt", "cxx", "d", "dae", "daf", "dart", "dat", "dataless",
    "davmount", "dbk", "dcr", "dd2", "ddd", "deb", "def", "der",
    "dfac", "dgc", "dic", "diff", "dir", "dis", "dist", "distz",
    "dll", "dmg", "dmp", "dms", "dna", "doc", "docm", "docx",
    "dot", "dotm", "dotx", "dp", "dpg", "dsc", "dssc", "dtb",
    "dtd", "dvi", "dwf", "dx", "dxp", "dxr", "ear", "edm",
    "edx", "efif", "ei6", "elc", "emb", "eml", "emma", "emz",
    "ent", "eot", "eps", "epub", "es3", "esa", "esf", "et3",
    "etx", "eva", "evy", "exe", "exi", "ext", "ez", "ez2",
    "ez3", "f", "f77", "f90", "fb", "fcdt", "fch", "fcs",
    "fdf", "fg5", "fgd", "fig", "flo", "flw", "flx", "fly",
    "fm", "fnc", "fodt", "for", "frm", "fs", "fsc", "ftc",
    "fti", "fxp", "fxpl", "fzs", "g2w", "g3w", "gac", "gal",
    "gam", "gau", "gbr", "gca", "gcd", "gcf", "gcg", "gdl",
    "gen", "geo", "gex", "gf", "ggb", "ggt", "ghf", "gim",
    "gjc", "gjf", "gml", "gmx", "gnumeric", "gph", "gpt", "gpx",
    "gqf", "gqs", "gram", "gre", "grv", "grxml", "gsf", "gtar",
    "gtm", "gtw", "gv", "gxf", "gxt", "h", "h++", "hal",
    "hbci", "hdf", "hh", "hin", "hlp", "hpgl", "hpid", "hpp",
    "hps", "hqx", "hs", "hta", "htc", "htke", "htm", "html",
    "hvd", "hvp", "hvs", "hxx", "i2g", "ica", "icc", "ice",
    "icm", "ics", "icz", "ifb", "ifm", "iges", "igl", "igm",
    "igs", "igx", "iif", "iii", "img", "imp", "ims", "in",
    "ink", "inkml", "inp", "ins", "iota", "ipfix", "ipk", "irm",
    "irp", "iso", "isp", "ist", "itp", "ivp", "ivu", "jad",
    "jam", "jar", "java", "jdx", "jisp", "jlt", "jmz", "jnlp",
    "joda", "js", "json", "karbon", "key", "kfo", "kia", "kil",
    "kin", "kml", "kmz", "kne", "knp", "kon", "kpr", "kpt",
    "ksp", "ktr", "ktz", "kwd", "kwt", "lasxml", "latex", "lbd",
    "lbe", "les", "lha", "lhs", "link66", "list3820", "listafp", "lnk",
    "log", "lostxml", "lrf", "lrm", "ltf", "ltx", "lwp", "lyx",
    "lzh", "lzx", "m13", "m14", "m21", "m3u", "m3u8", "ma",
    "mads", "mag", "man", "manifest", "mar", "markdown", "mb", "mbk",
    "mbox", "mc1", "mcd", "mcm", "md", "mdb", "me", "mesh",
    "meta4", "metalink", "mets", "mfm", "mft", "mgp", "mgz", "mie",
    "mif", "mjs", "mlp", "mm", "mmd", "mmf", "mml", "mny",
    "mobi", "moc", "mods", "mol", "mol2", "moo", "mop", "mp21",
    "mpc", "mpkg", "mpm", "mpn", "mpp", "mpt", "mpy", "mqy",
    "mrc", "mrcx", "ms", "mseed", "mseq", "msf", "msh", "msi",
    "msl", "msm", "msp", "msty", "mts", "mus", "mvb", "mwf",
    "mxf", "mxl", "mxml", "mxs", "n-gage", "n3", "nb", "nbp",
    "nc", "ncx", "nfo", "ngdat", "nitf", "nlu", "nml", "nnd",
    "nns", "nnw", "nsc", "nsf", "ntf", "nwc", "nzb", "o",
    "oa2", "oa3", "oas", "obd", "obj", "oda", "odb", "odc",
    "odf", "odg", "odi", "odm", "odp", "ods", "odt", "ogx",
    "old", "opf", "opml", "oprc", "org", "osf", "otc", "otf",
    "otg", "oth", "oti", "otp", "ots", "ott", "oxps", "oxt",
    "oza", "p", "p10", "p12", "p7b", "p7c", "p7m", "p7r",
    "p7s", "p8", "pac", "pas", "patch", "paw", "pbd", "pcap",
    "pcf", "pcl", "pdb", "pdf", "pem", "pfa", "pfb", "pfm",
    "pfr", "pfx", "pgn", "pgp", "php", "php3", "php4", "phps",
    "pht", "pk", "pkg", "pki", "pkipath", "pl", "plb", "plc",
    "plf", "pm", "pml", "portpkg", "pot", "potm", "potx", "ppam",
    "ppd", "pps", "ppsm", "ppsx", "ppt", "pptm", "pptx", "pqa",
    "prc", "pre", "prf", "prt", "ps", "psb", "psf", "pskcxml",
    "ptid", "pub", "pvb", "pwn", "py", "pyc", "pyo", "qam",
    "qbo", "qfx", "qps", "qtl", "qwd", "qwt", "qxb", "qxd",
    "qxl", "qxt", "rar", "rcprofile", "rd", "rdf", "rdz", "rep",
    "res", "rif", "ris", "rl", "rld", "rms", "rmvb", "rnc",
    "roa", "roff", "ros", "rp9", "rpm", "rpss", "rpst", "rq",
    "rs", "rsd", "rss", "rtf", "rtx", "run", "rxn", "s",
    "saf", "sc", "scd", "scm", "scq", "scs", "sct", "sd",
    "sda", "sdc", "sdd", "sdf", "sdkd", "sdkm", "sdp", "sds",
    "sdw", "sea", "see", "seed", "sema", "semd", "semf", "ser",
    "sfd-hdstx", "sfs", "sfv", "sgf", "sgl", "sgm", "sgml", "sh",
    "shar", "shf", "sig", "sik", "silo", "sis", "sisx", "sit",
    "sitx", "skd", "skm", "skp", "skt", "sldm", "sldx", "slt",
    "sm", "smf", "smi", "smil", "smzip", "snf", "so", "spc",
    "spf", "spl", "spot", "spp", "spq", "sql", "src", "srt",
    "sru", "srx", "sse", "ssf", "ssml", "st", "stc", "std",
    "stf", "sti", "stk", "stl", "str", "stw", "sty", "sub",
    "sus", "susp", "sv4cpio", "sv4crc", "svc", "svd", "sw", "swa",
    "swf", "swi", "sxc", "sxd", "sxg", "sxi", "sxm", "sxw",
    "t", "t3", "taglet", "tao", "tar", "taz", "tbz", "tcap",
    "tcl", "teacher", "tei", "teicorpus", "tex", "texi", "texinfo", "text",
    "tfi", "tfm", "tgf", "tgz", "thmx", "tk", "tm", "tmo",
    "torrent", "tpl", "tpt", "tr", "tra", "trm", "ts", "tsd",
    "tsp", "tsv", "ttc", "ttf", "ttl", "twd", "twds", "txd",
    "txf", "txt", "u32", "udeb", "ufd", "ufdl", "ulx", "umj",
    "unityweb", "uoml", "uri", "uris", "ustar", "utz", "uu", "uvd",
    "uvf", "uvt", "uvvd", "uvvf", "uvvt", "uvvx", "uvvz", "uvx",
    "uvz", "val", "vcard", "vcd", "vcf", "vcg", "vcs", "vcx",
    "vis", "vmd", "vms", "vor", "vox", "vrm", "vrml", "vs",
    "vsd", "vsf", "vss", "vst", "vsw", "vtt", "vtu", "vxml",
    "w3d", "wad", "war", "wasm", "wbs", "wbxml", "wcm", "wdb",
    "wg", "wgt", "wk", "wks", "wmd", "wml", "wmlc", "wmls",
    "wmlsc", "wmz", "woff", "woff2", "wp5", "wpd", "wpl", "wps",
    "wqd", "wri", "wrl", "wsc", "wsdl", "wspolicy", "wtb", "wz",
    "x32", "x3d", "x3db", "x3dv", "x3dvz", "xap", "xar", "xbd",
    "xdf", "xdm", "xdp", "xdssc", "xdw", "xer", "xfdf", "xfdl",
    "xht", "xhtml", "xhvml", "xla", "xlam", "xlb", "xlc", "xlf",
    "xlm", "xls", "xlsb", "xlsm", "xlsx", "xlt", "xltm", "xltx",
    "xlw", "xml", "xo", "xop", "xpi", "xpl", "xpr", "xps",
    "xpw", "xpx", "xsl", "xslt", "xsm", "xspf", "xul", "xvm",
    "xvml", "xyz", "xz", "yang", "yin", "z1", "z2", "z3",
    "z4", "z5", "z6", "z7", "z8", "zaz", "zip", "zir",
    "zirz", "zmm", "zmt",
];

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
    let name = path.rsplit('/').next().unwrap_or_default();
    let Some((_, extension)) = name.rsplit_once('.') else {
        return MediaKind::Image;
    };
    let extension = extension.to_ascii_lowercase();
    let listed = |table: &[&str]| table.binary_search(&extension.as_str()).is_ok();
    if listed(VIDEO_EXTENSIONS) {
        MediaKind::Video
    } else if listed(AUDIO_EXTENSIONS) {
        MediaKind::Audio
    } else if listed(OTHER_EXTENSIONS) {
        MediaKind::Other
    } else {
        MediaKind::Image
    }
}

/// Whether the text is a URI reference by the grammar of RFC 3986.
fn is_uri_reference(text: &str) -> bool {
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

/// Whether raw TeX is a math environment, which is rendered as display math.
fn is_math_environment(format: &str, source: &str) -> bool {
    matches!(format.to_ascii_lowercase().as_str(), "tex" | "latex")
        && source
            .strip_prefix("\\begin{")
            .and_then(|rest| rest.split_once('}'))
            .is_some_and(|(name, _)| {
                matches!(
                    name.strip_suffix('*').unwrap_or(name),
                    "align"
                        | "alignat"
                        | "displaymath"
                        | "dmath"
                        | "eqnarray"
                        | "equation"
                        | "flalign"
                        | "gather"
                        | "math"
                        | "multline"
                )
            })
}

#[cfg(test)]
mod tests {
    use super::{MediaKind, media_kind};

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
