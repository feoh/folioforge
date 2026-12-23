//! The outline of a document and its table of contents.

use super::attributes::output_identifier;
use super::flow::Flow;
use super::markup::Markup;
use super::render::Renderer;
use crate::passes::SectionEntry;
use folio_core::model::Inline;

/// A section with those below it.
pub(crate) struct Entry {
    pub identifier: String,
    pub title: Vec<Inline>,
    pub number: Option<String>,
    pub level: i64,
    pub children: Vec<Entry>,
}

/// Outline of the sections. Those marked as unlisted are only part of it when
/// they are numbered.
pub(crate) fn outline(flows: &[Flow<'_>]) -> Vec<Entry> {
    let mut entries = Vec::new();
    for flow in flows {
        let mut flow = flow;
        while let Flow::Div(_, children) = flow
            && let [child @ (Flow::Div(..) | Flow::Section(_))] = children.as_slice()
        {
            flow = child;
        }
        let Flow::Section(section) = flow else {
            continue;
        };
        let classes = &section.heading.attr.classes;
        if section.heading.number.is_none() && classes.iter().any(|class| class == "unlisted") {
            continue;
        }
        entries.push(Entry {
            identifier: section.identifier().to_owned(),
            // The reference names a slide without a heading like this.
            title: if section.is_untitled {
                vec![Inline::Str("\0".into())]
            } else {
                section.heading.title.to_vec()
            },
            number: section.heading.number.clone().or_else(|| {
                let numbers = &section.heading.attr.key_values;
                let given = numbers.iter().find(|(name, _)| name == "number");
                given.map(|(_, number)| number.clone())
            }),
            level: section.heading.level,
            children: outline(&section.children),
        });
    }
    entries
}

/// The nested list of links to the sections, if there are any at the depths
/// that the options ask for.
pub(crate) fn render(renderer: &mut Renderer<'_>, outline: &[Entry]) -> Option<Markup> {
    let mut sections = Vec::new();
    collect(
        outline,
        i64::try_from(renderer.options.toc_depth).unwrap_or(i64::MAX),
        1,
        renderer.options.number_sections,
        &mut sections,
    );
    if sections.is_empty() {
        return None;
    }
    let mut out = Markup::default();
    // All identifiers in here get the prefix of links to slides.
    let prefix = format!(
        "{}{}",
        renderer.fragment_prefix(),
        renderer.identifier_prefix
    );
    let outer = std::mem::replace(&mut renderer.identifier_prefix, prefix);
    toc_list(renderer, &sections, &mut out);
    renderer.identifier_prefix = outer;
    // The list is the first block after the notes of the metadata. The place
    // for these notes has the prefix of a slide too, but the notes have not.
    renderer.note_place_prefix = renderer.fragment_prefix();
    renderer.block_notes(&mut out);
    renderer.note_place_prefix = "";
    Some(out)
}

fn collect(
    entries: &[Entry],
    depth: i64,
    nesting: i64,
    numbered: bool,
    output: &mut Vec<SectionEntry>,
) {
    for entry in entries.iter().filter(|entry| entry.level <= depth) {
        output.push(SectionEntry {
            level: nesting,
            identifier: entry.identifier.clone(),
            title: entry.title.clone(),
            unnumbered: entry.number.is_none(),
            unlisted: false,
            number: entry.number.as_deref().filter(|_| numbered).map(|number| {
                number
                    .split('.')
                    .filter_map(|part| part.parse().ok())
                    .collect()
            }),
        });
        collect(&entry.children, depth, nesting + 1, numbered, output);
    }
}

/// Render outline entries as nested lists of links.
fn toc_list(
    renderer: &mut Renderer<'_>,
    entries: &[crate::passes::SectionEntry],
    out: &mut Markup,
) {
    out.open("ul", &renderer.incremental_class());
    out.newline();
    let mut index = 0;
    while index < entries.len() {
        let entry = &entries[index];
        let end = entries[index + 1..]
            .iter()
            .position(|other| other.level <= entry.level)
            .map_or(entries.len(), |length| index + 1 + length);
        out.open("li", &renderer.incremental_item_class());
        if !entry.identifier.is_empty() {
            let url = renderer.fragment_url(&entry.identifier);
            out.open(
                "a",
                &[
                    ("href".into(), renderer.url(&url)),
                    (
                        "id".into(),
                        renderer.generated_identifier(format_args!(
                            "toc-{}",
                            output_identifier(&entry.identifier, renderer.keeps_identifiers())
                        )),
                    ),
                ],
            );
        }
        if let Some(number) = &entry.number {
            out.open("span", &[("class".into(), "toc-section-number".into())]);
            out.text(&crate::passes::number_text(number));
            out.close("span");
            out.space();
        }
        renderer.inlines(&without_links_and_notes(&entry.title), out);
        if !entry.identifier.is_empty() {
            out.close("a");
        }
        if index + 1 < end {
            out.newline();
            toc_list(renderer, &entries[index + 1..end], out);
        }
        out.close("li");
        out.newline();
        index = end;
    }
    out.close("ul");
}

pub(crate) fn without_links_and_notes(inlines: &[Inline]) -> Vec<Inline> {
    let mut output = Vec::new();
    for inline in inlines {
        let nested = without_links_and_notes;
        output.push(match inline {
            Inline::Note(_) => continue,
            Inline::Link(_, children, _) => {
                output.extend(nested(children));
                continue;
            }
            Inline::Emph(children) => Inline::Emph(nested(children)),
            Inline::Underline(children) => Inline::Underline(nested(children)),
            Inline::Strong(children) => Inline::Strong(nested(children)),
            Inline::Strikeout(children) => Inline::Strikeout(nested(children)),
            Inline::Superscript(children) => Inline::Superscript(nested(children)),
            Inline::Subscript(children) => Inline::Subscript(nested(children)),
            Inline::SmallCaps(children) => Inline::SmallCaps(nested(children)),
            Inline::Quoted(kind, children) => Inline::Quoted(*kind, nested(children)),
            Inline::Cite(citations, children) => Inline::Cite(citations.clone(), nested(children)),
            Inline::Span(attr, children) => Inline::Span(attr.clone(), nested(children)),
            other => other.clone(),
        });
    }
    output
}
