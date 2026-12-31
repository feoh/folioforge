//! Document blocks arranged into the sections their headings open.

use folio_core::model::{Attr, Block, Inline};
use std::collections::HashSet;

/// Deepest nesting of section elements; documents may name any heading level.
const MAX_SECTION_DEPTH: usize = 512;

#[derive(Debug)]
pub(crate) struct Heading<'a> {
    pub level: i64,
    pub attr: &'a Attr,
    /// The heading's own identifier, or that of a Div it was merged with.
    pub identifier: &'a str,
    pub title: &'a [Inline],
    pub number: Option<String>,
    /// Whether a Div around the section is already gone or merged.
    pub merged: bool,
}

impl Heading<'_> {
    /// Whether an attribute belongs on a section element, which the heading
    /// then opens at every level.
    fn has_role(&self) -> bool {
        self.attr.key_values.iter().any(|(name, _)| is_role(name))
    }

    /// The names of the attributes that the heading shows, its number included.
    pub fn attribute_names(&self) -> HashSet<&str> {
        let number = self.number.as_ref().map(|_| "number");
        let own = self.attr.key_values.iter().map(|(name, _)| name.as_str());
        own.chain(number).collect()
    }
}

/// Whether an attribute of a heading says what its section is.
pub(super) fn is_role(name: &str) -> bool {
    matches!(name, "role" | "epub:type")
}

#[derive(Debug)]
pub(crate) struct Section<'a> {
    pub heading: Heading<'a>,
    /// The Div that held nothing but this section and became its element.
    pub div: Option<&'a Attr>,
    /// Whether the heading level is deep enough to only head a merged Div.
    pub flat: bool,
    /// Whether the heading does not share its attributes with the element.
    pub keeps_heading: bool,
    /// Whether a slide break stands in for the heading.
    pub is_untitled: bool,
    pub children: Vec<Flow<'a>>,
}

impl<'a> Section<'a> {
    /// A Div that only holds its section names it.
    pub fn identifier(&self) -> &'a str {
        match self.div {
            Some(div) if !div.identifier.is_empty() => &div.identifier,
            _ => self.heading.identifier,
        }
    }

    /// The number that contents and file names show, which an unnumbered
    /// heading can have as an attribute.
    pub fn shown_number(&self) -> Option<&str> {
        let given = || super::render::attribute(self.heading.attr, "number");
        self.heading.number.as_deref().or_else(given)
    }

    /// The number in the name of a file, which a Div can give as well.
    pub fn file_number(&self) -> Option<&str> {
        let given = || {
            let mut pairs = self.div?.key_values.iter().rev();
            let (_, number) = pairs.find(|(name, _)| name == "number")?;
            Some(number.as_str())
        };
        self.shown_number().or_else(given)
    }
}

#[derive(Debug)]
pub(crate) enum Flow<'a> {
    Block(&'a Block),
    /// A heading that opens no element of its own.
    Heading(Heading<'a>),
    Section(Section<'a>),
    Div(&'a Attr, Vec<Flow<'a>>),
    /// Leaves an empty line and nothing else.
    Empty,
    /// Ends the section of a flat heading that came out of a Div.
    SectionEnd,
    /// The place for the notes of a section that an item of this level ends.
    SectionNotes(i64),
}

impl Flow<'_> {
    /// Level at which this item ends the sections before it.
    pub fn leading_level(&self) -> Option<i64> {
        match self {
            Self::Block(_) | Self::Empty | Self::SectionEnd => None,
            Self::SectionNotes(level) => Some(*level),
            Self::Heading(heading) => Some(heading.level),
            Self::Section(section) => Some(section.heading.level),
            Self::Div(_, children) => children.first().and_then(Self::leading_level),
        }
    }

    /// Whether this item is or contains a section, or claims to be one.
    pub fn has_section(&self) -> bool {
        match self {
            Self::Heading(_) | Self::Section(_) => true,
            Self::Div(attr, children) => {
                attr.classes.first().is_some_and(|class| class == "section")
                    || children.iter().any(Self::has_section)
            }
            Self::Block(_) | Self::Empty | Self::SectionEnd | Self::SectionNotes(_) => false,
        }
    }

    /// Whether this item is a section with an element, or claims to be one.
    pub fn is_section(&self) -> bool {
        match self {
            Self::Section(_) => true,
            Self::Div(attr, _) => super::render::has_section_class(attr),
            Self::Block(block) => super::render::is_section(block),
            _ => false,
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

    pub fn number_from(mut self, offset: &[i64], shallowest: Option<i64>) -> Self {
        self.counters = Some(offset.to_vec());
        self.level_shift = crate::passes::section_level_shift(shallowest, offset);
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
            let role = heading.has_role();
            // A role on a heading belongs to its section wrapper at every level.
            if heading.level > self.section_level && !role {
                current(&mut open, &mut root).push(Flow::Heading(heading));
                continue;
            }
            if self.depth + open.len() >= MAX_SECTION_DEPTH {
                return Err(format!(
                    "section nesting exceeds {MAX_SECTION_DEPTH} levels"
                ));
            }
            let flat = role && heading.level > self.section_level;
            open.push(Section {
                heading,
                div: None,
                flat,
                keeps_heading: false,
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
            // A number that the heading has already takes the place of its own.
            .map(|number| {
                super::render::attribute(attr, "number")
                    .map_or_else(|| crate::passes::number_text(&number), str::to_owned)
            });
        Heading {
            level,
            attr,
            identifier: &attr.identifier,
            title,
            number,
            merged: false,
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

/// Whether a Div never becomes the section in it: notebook cells and columns.
pub(crate) fn stays_container(attr: &Attr) -> bool {
    let mut classes = attr.classes.iter();
    classes.any(|class| matches!(class.as_str(), "cell" | "column" | "columns"))
}

/// A Div around exactly one section becomes that section, or disappears when
/// it has no attributes.
fn arrange_div<'a>(attr: &'a Attr, mut children: Vec<Flow<'a>>) -> Vec<Flow<'a>> {
    if stays_container(attr) {
        return vec![Flow::Div(attr, children)];
    }
    let level = match children.first() {
        Some(Flow::Heading(heading)) if !heading.merged => heading.level,
        Some(Flow::Section(section)) if !section.heading.merged => section.heading.level,
        _ => return vec![Flow::Div(attr, children)],
    };
    let one_section = children[1..]
        .iter()
        .all(|flow| flow.leading_level().is_none_or(|other| other > level));
    if !one_section {
        return vec![Flow::Div(attr, children)];
    }
    if attr.identifier.is_empty()
        && attr.classes.is_empty()
        && attr.key_values.is_empty()
        && let Some(Flow::Section(section)) = children.first_mut()
    {
        section.heading.merged = true;
        return children;
    }
    match children.remove(0) {
        Flow::Section(section) => vec![Flow::Section(Section {
            heading: Heading {
                merged: true,
                ..section.heading
            },
            div: Some(attr),
            ..section
        })],
        Flow::Heading(heading) if !needs_element(Some(attr), &heading) => {
            let identifier = if attr.identifier.is_empty() {
                heading.identifier
            } else {
                &attr.identifier
            };
            children.insert(
                0,
                Flow::Heading(Heading {
                    identifier,
                    merged: true,
                    ..heading
                }),
            );
            children.push(Flow::SectionEnd);
            children
        }
        Flow::Heading(heading) => vec![Flow::Section(Section {
            heading: Heading {
                merged: true,
                ..heading
            },
            div: Some(attr),
            flat: true,
            keeps_heading: false,
            is_untitled: false,
            children,
        })],
        other => vec![other],
    }
}

/// Turn sections back into headings followed by their content, the form that
/// [`FlowBuilder`] gives when no heading opens a section element.
pub(crate) fn flatten(flows: Vec<Flow<'_>>) -> Vec<Flow<'_>> {
    let mut output = Vec::new();
    for flow in flows {
        match flow {
            Flow::Section(section) if needs_element(section.div, &section.heading) => {
                output.push(Flow::Section(Section {
                    flat: true,
                    children: flatten(section.children),
                    ..section
                }));
            }
            Flow::Section(section) => {
                let merged = section.heading.merged;
                output.push(Flow::Heading(Heading {
                    identifier: section.identifier(),
                    ..section.heading
                }));
                output.append(&mut flatten(section.children));
                if merged {
                    output.push(Flow::SectionEnd);
                }
            }
            Flow::Div(attr, children) => output.push(Flow::Div(attr, flatten(children))),
            other => output.push(other),
        }
    }
    output
}

/// Whether a section says something that its heading does not, or the other way
/// round, so that the heading alone cannot stand for it. An element leaves the
/// class `section` to the heading, and takes over its role.
fn needs_element(div: Option<&Attr>, heading: &Heading<'_>) -> bool {
    heading.has_role()
        || heading.attr.classes.iter().any(|class| class == "section")
        || div.is_some_and(|div| !adds_only_an_identifier(div, heading))
}

/// Whether a Div says nothing that its heading does not say already, except
/// for an identifier the heading can take over.
fn adds_only_an_identifier(div: &Attr, heading: &Heading<'_>) -> bool {
    let classes = heading.attr.classes.iter().collect::<HashSet<_>>();
    // The values of the heading win.
    let names = heading.attribute_names();
    (div.identifier.is_empty()
        || heading.identifier.is_empty()
        || div.identifier == heading.identifier)
        && (div.classes.iter()).all(|class| class == "section" || classes.contains(class))
        && (div.key_values.iter()).all(|(name, _)| names.contains(name.as_str()))
}

#[cfg(test)]
mod tests {
    use super::{Flow, FlowBuilder, Source, flatten};
    use folio_core::model::{Attr, Block, Inline};

    fn heading(classes: &[&str], names: &[&str]) -> Block {
        let title = vec![Inline::Str("Tide".into())];
        Block::Header(1, attr(classes, names), title)
    }

    fn attr(classes: &[&str], names: &[&str]) -> Attr {
        let mut attr = Attr::empty();
        attr.classes = classes.iter().map(|class| (*class).into()).collect();
        attr.key_values = (names.iter())
            .map(|name| ((*name).into(), "1".into()))
            .collect();
        attr
    }

    fn has_element(block: &Block, level: i64, is_page: bool) -> bool {
        let flows = FlowBuilder::new(level)
            .number_from(&[], Some(1))
            .build([Source::Block(block)])
            .unwrap();
        let flows = if is_page { flatten(flows) } else { flows };
        matches!(flows[0], Flow::Section(_))
    }

    #[test]
    fn roles_open_section_elements_at_every_level() {
        for name in ["role", "epub:type"] {
            assert!(has_element(&heading(&[], &[name]), i64::MIN, false));
        }
        assert!(!has_element(&heading(&[], &["title"]), i64::MIN, false));
    }

    #[test]
    fn class_section_opens_an_element_on_pages_and_in_divisions() {
        let section = heading(&["section"], &[]);
        assert!(!has_element(&section, i64::MIN, false));
        assert!(has_element(&section, i64::MAX, true));
        let division = Block::Div(Attr::empty(), vec![section]);
        assert!(has_element(&division, i64::MIN, false));
    }

    #[test]
    fn number_of_a_heading_stands_for_that_of_its_division() {
        let number = attr(&[], &["number"]);
        let division = Block::Div(number.clone(), vec![heading(&[], &[])]);
        assert!(!has_element(&division, i64::MIN, false));
        let unnumbered = heading(&["unnumbered"], &[]);
        assert!(has_element(
            &Block::Div(number, vec![unnumbered]),
            i64::MIN,
            false
        ));
    }

    #[test]
    fn many_attributes_of_a_division_and_its_heading_take_linear_time() {
        let limit = std::time::Duration::from_secs(1);
        crate::linear_time::assert_linear("attributes", 50_000, limit, |size| {
            let names = (0..size).map(|i| format!("x{i}")).collect::<Vec<_>>();
            let names = names.iter().map(String::as_str).collect::<Vec<_>>();
            let division = Block::Div(attr(&names, &names), vec![heading(&names, &names)]);
            assert!(!has_element(&division, i64::MIN, false));
        });
    }
}
