//! Document blocks arranged into the sections their headings open.

use folio_core::model::{Attr, Block, Inline};

/// Deepest nesting of section elements; documents may name any heading level.
const MAX_SECTION_DEPTH: usize = 512;

#[derive(Debug)]
pub(crate) struct Heading<'a> {
    pub level: i64,
    pub attr: &'a Attr,
    pub title: &'a [Inline],
    pub number: Option<String>,
}

#[derive(Debug)]
pub(crate) struct Section<'a> {
    pub heading: Heading<'a>,
    /// The Div that held nothing but this section and became its element.
    pub div: Option<&'a Attr>,
    /// Whether the heading level is deep enough to only head a merged Div.
    pub flat: bool,
    /// Whether a slide break stands in for the heading.
    pub is_untitled: bool,
    pub children: Vec<Flow<'a>>,
}

#[derive(Debug)]
pub(crate) enum Flow<'a> {
    Block(&'a Block),
    /// A heading that opens no element of its own.
    Heading(Heading<'a>),
    Section(Section<'a>),
    Div(&'a Attr, Vec<Flow<'a>>),
}

impl Flow<'_> {
    /// Level at which this item ends the sections before it.
    fn leading_level(&self) -> Option<i64> {
        match self {
            Self::Block(_) => None,
            Self::Heading(heading) => Some(heading.level),
            Self::Section(section) => Some(section.heading.level),
            Self::Div(_, children) => children.first().and_then(Self::leading_level),
        }
    }
}

/// A source item: a document block, or a slide break standing in for an
/// untitled heading.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Source<'a> {
    Block(&'a Block),
    UntitledHeading { level: i64, attr: &'a Attr },
}

pub(crate) struct FlowBuilder {
    /// Deepest heading level that opens a section element.
    section_level: i64,
    counters: Option<Vec<i64>>,
    /// Added to every level so that the shallowest numbered heading is level 1.
    level_shift: i64,
    depth: usize,
}

impl FlowBuilder {
    pub fn new(section_level: i64) -> Self {
        Self {
            section_level,
            counters: None,
            level_shift: 0,
            depth: 0,
        }
    }

    pub fn number_from(mut self, offset: &[i64], shallowest: i64) -> Self {
        self.counters = Some(offset.to_vec());
        self.level_shift = 1_i64.saturating_sub(shallowest).max(0);
        self
    }

    pub fn build<'a>(
        &mut self,
        sources: impl IntoIterator<Item = Source<'a>>,
    ) -> Result<Vec<Flow<'a>>, String> {
        let mut root = Vec::new();
        let mut open: Vec<Section<'a>> = Vec::new();
        for source in sources {
            let heading = match source {
                Source::UntitledHeading { level, attr } => self.heading(level, attr, &[]),
                Source::Block(Block::Header(level, attr, title)) => {
                    self.heading(*level, attr, title)
                }
                Source::Block(Block::Div(attr, blocks)) => {
                    self.depth += open.len();
                    let children = self.build(blocks.iter().map(Source::Block))?;
                    self.depth -= open.len();
                    for flow in arrange_div(attr, children) {
                        if let Some(level) = flow.leading_level() {
                            close_from(level, &mut open, &mut root);
                        }
                        current(&mut open, &mut root).push(flow);
                    }
                    continue;
                }
                Source::Block(block) => {
                    current(&mut open, &mut root).push(Flow::Block(block));
                    continue;
                }
            };
            close_from(heading.level, &mut open, &mut root);
            if heading.level > self.section_level {
                current(&mut open, &mut root).push(Flow::Heading(heading));
                continue;
            }
            if self.depth + open.len() >= MAX_SECTION_DEPTH {
                return Err(format!(
                    "section nesting exceeds {MAX_SECTION_DEPTH} levels"
                ));
            }
            open.push(Section {
                heading,
                div: None,
                flat: false,
                is_untitled: matches!(source, Source::UntitledHeading { .. }),
                children: Vec::new(),
            });
        }
        close_from(i64::MIN, &mut open, &mut root);
        Ok(root)
    }

    fn heading<'a>(&mut self, level: i64, attr: &'a Attr, title: &'a [Inline]) -> Heading<'a> {
        let unnumbered = attr.classes.iter().any(|class| class == "unnumbered");
        let number = self
            .counters
            .as_mut()
            .filter(|_| !unnumbered)
            .and_then(|counters| {
                crate::passes::advance_section_number(
                    level.saturating_add(self.level_shift),
                    counters,
                )
            })
            .map(|number| crate::passes::number_text(&number));
        Heading {
            level,
            attr,
            title,
            number,
        }
    }
}

fn current<'s, 'a>(
    open: &'s mut [Section<'a>],
    root: &'s mut Vec<Flow<'a>>,
) -> &'s mut Vec<Flow<'a>> {
    open.last_mut()
        .map_or(root, |section| &mut section.children)
}

fn close_from<'a>(level: i64, open: &mut Vec<Section<'a>>, root: &mut Vec<Flow<'a>>) {
    while open
        .last()
        .is_some_and(|section| section.heading.level >= level)
    {
        if let Some(section) = open.pop() {
            current(open, root).push(Flow::Section(section));
        }
    }
}

/// A Div around exactly one section becomes that section, or disappears when
/// it has no attributes.
fn arrange_div<'a>(attr: &'a Attr, mut children: Vec<Flow<'a>>) -> Vec<Flow<'a>> {
    let level = match children.first() {
        Some(Flow::Heading(heading)) => heading.level,
        Some(Flow::Section(section)) if section.div.is_none() => section.heading.level,
        _ => return vec![Flow::Div(attr, children)],
    };
    let one_section = children[1..]
        .iter()
        .all(|flow| flow.leading_level().is_none_or(|other| other > level));
    if !one_section {
        return vec![Flow::Div(attr, children)];
    }
    if attr.identifier.is_empty() && attr.classes.is_empty() && attr.key_values.is_empty() {
        return children;
    }
    match children.remove(0) {
        Flow::Section(section) => vec![Flow::Section(Section {
            div: Some(attr),
            ..section
        })],
        Flow::Heading(heading) => vec![Flow::Section(Section {
            heading,
            div: Some(attr),
            flat: true,
            is_untitled: false,
            children,
        })],
        other => vec![other],
    }
}
