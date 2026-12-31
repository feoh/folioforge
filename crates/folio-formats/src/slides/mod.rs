//! HTML slide shows: dzslides, reveal.js, S5, Slideous and Slidy.
//!
//! A slide show is an HTML document whose sections, down to the slide level,
//! are slides; `html` renders everything inside them.

use crate::html::HtmlWriter;
use crate::html::flow::{Flow, FlowBuilder, Section, Source};
use crate::html::markup::Markup;
use crate::html::render::{Renderer, heading_tag};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Attr, Block, Document};
use folio_core::resource::ConversionContext;
use std::ops::Range;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlideFormat {
    DzSlides,
    RevealJs,
    S5,
    Slideous,
    Slidy,
}

/// What a format does with a Div of class `notes`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SpeakerNotes {
    Aside,
    Div,
    Dropped,
}

impl SlideFormat {
    pub const ALL: [Self; 5] = [
        Self::DzSlides,
        Self::RevealJs,
        Self::S5,
        Self::Slideous,
        Self::Slidy,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::DzSlides => "dzslides",
            Self::RevealJs => "revealjs",
            Self::S5 => "s5",
            Self::Slideous => "slideous",
            Self::Slidy => "slidy",
        }
    }

    pub(crate) const fn is_html5(self) -> bool {
        matches!(self, Self::DzSlides | Self::RevealJs)
    }

    pub(crate) const fn speaker_notes(self) -> SpeakerNotes {
        match self {
            Self::DzSlides => SpeakerNotes::Div,
            Self::RevealJs => SpeakerNotes::Aside,
            Self::S5 | Self::Slideous | Self::Slidy => SpeakerNotes::Dropped,
        }
    }

    /// Class of the container for what follows a pause.
    pub(crate) const fn pause_class(self) -> &'static str {
        match self {
            Self::RevealJs => "fragment",
            _ => "incremental",
        }
    }
}

/// Whether the first block starts a slide by itself.
fn starts_slide(document: &Document, slide_level: i64) -> bool {
    match document.blocks.first() {
        Some(Block::HorizontalRule) => true,
        Some(Block::Header(level, _, _)) => *level <= slide_level,
        Some(Block::Div(_, blocks)) => {
            matches!(blocks.first(), Some(Block::Header(level, _, _)) if *level <= slide_level)
        }
        _ => false,
    }
}

fn is_untitled_break(blocks: &[Block], index: usize, slide_level: i64) -> bool {
    matches!(blocks[index], Block::HorizontalRule)
        && !matches!(
            blocks.get(index + 1),
            Some(Block::Header(level, _, _)) if *level == slide_level
        )
}

pub(crate) fn has_untitled_slide(document: &Document, slide_level: i64) -> bool {
    !starts_slide(document, slide_level)
        || (0..document.blocks.len())
            .any(|index| is_untitled_break(&document.blocks, index, slide_level))
}

/// Arrange a document into slides. The first slide needs no heading, and a
/// horizontal rule starts another one like it.
pub(crate) fn slide_flows<'a>(
    document: &'a Document,
    slide_level: i64,
    untitled: &'a Attr,
    mut builder: FlowBuilder,
) -> Result<Vec<Flow<'a>>, String> {
    let untitled = Source::UntitledHeading {
        level: slide_level,
        attr: untitled,
    };
    let mut sources = Vec::with_capacity(document.blocks.len() + 1);
    if !starts_slide(document, slide_level) {
        sources.push(untitled);
    }
    for (index, block) in document.blocks.iter().enumerate() {
        if !matches!(block, Block::HorizontalRule) {
            sources.push(Source::Block(block));
            continue;
        }
        if is_untitled_break(&document.blocks, index, slide_level) {
            sources.push(untitled);
        }
    }
    builder.build(sources)
}

impl Renderer<'_> {
    pub(crate) fn is_slide(&self, section: &Section<'_>) -> bool {
        section.heading.level <= self.slide_level && !section.flat
    }

    pub(crate) fn slide(&mut self, section: &Section<'_>, out: &mut Markup) {
        let is_title_slide = section.heading.level < self.slide_level;
        // A title slide holds what precedes the first section under it.
        let own = if is_title_slide {
            section
                .children
                .iter()
                .position(Flow::has_section)
                .unwrap_or(section.children.len())
        } else {
            section.children.len()
        };
        let (content, inner) = section.children.split_at(own);
        // A slide that holds this one in a Div leaves no room for a stack.
        let stacks = self.slides == Some(SlideFormat::RevealJs)
            && !self.in_slide_stack
            && !self.in_slide
            && !inner.is_empty();
        if stacks {
            out.open("section", &[]);
            out.newline();
        }
        let own = self.slide_element(section, content, is_title_slide, out);
        if !is_title_slide {
            self.repeated.move_to_end(own);
            return;
        }
        out.newline();
        if !inner.is_empty() {
            let outer = std::mem::replace(&mut self.in_slide_stack, true);
            self.flows(inner, out);
            self.in_slide_stack = outer;
            // What follows the last slide in this section is on none.
            self.section_notes(out);
        }
        self.repeated.move_to_end(own);
        if stacks {
            out.close("section");
        } else if !inner.is_empty() {
            out.newline();
        }
    }

    /// Render the element of a slide, and tell where the attributes that it
    /// repeats are recorded.
    fn slide_element(
        &mut self,
        section: &Section<'_>,
        content: &[Flow<'_>],
        is_title_slide: bool,
        out: &mut Markup,
    ) -> Range<usize> {
        let level = format!("level{}", section.heading.level);
        let mut kinds = vec!["slide"];
        if is_title_slide {
            kinds.insert(0, "title-slide");
        }
        if !self.html5 {
            kinds.push("section");
        }
        kinds.push(&level);
        let repeated = self.repeated;
        let (attributes, own) = repeated.during(|| self.section_attributes(section, &kinds));
        let tag = self.section_tag();
        out.open(tag, &attributes);
        out.newline();
        if !section.is_untitled {
            let heading = if self.slides == Some(SlideFormat::Slidy) {
                "h1"
            } else {
                heading_tag(section.heading.level)
            };
            self.section_heading(section, heading, out);
            self.block_notes(out);
        }
        let outer = std::mem::replace(&mut self.in_slide, true);
        if is_title_slide {
            out.newline();
            self.flows(content, out);
        } else {
            self.lines_after(content, out);
        }
        self.in_slide = outer;
        // The notes of a title slide are left to the next slide in its section,
        // or follow the title slide. Pandoc loses them if there is none.
        if !is_title_slide {
            self.section_notes(out);
        }
        out.newline();
        out.close(tag);
        own
    }
}

pub struct SlideWriter {
    format: SlideFormat,
}

impl SlideWriter {
    pub const fn new(format: SlideFormat) -> Self {
        Self { format }
    }
}

impl Writer for SlideWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        HtmlWriter::for_slides(self.format).write(document, options, context, sink)
    }
}
