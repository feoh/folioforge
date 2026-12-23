//! Pure, ordered document transformations shared by format adapters.

use folio_core::model::{Block, Caption, Document, Inline};
use std::collections::{HashMap, HashSet};

/// Identifier generation settings applied by a reader or writer profile.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IdentifierOptions {
    pub enabled: bool,
    /// GitHub-style identifiers keep leading digits and marks the way
    /// Pandoc's gfm_auto_identifiers does.
    pub gfm: bool,
    pub ascii_only: bool,
}

/// One heading in a writer-independent document outline.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionEntry {
    pub level: i64,
    pub identifier: String,
    pub title: Vec<Inline>,
    /// Whether the heading carries the `unnumbered` class.
    pub unnumbered: bool,
    /// Number components are present only when requested and within the
    /// bounded section-depth budget.
    pub number: Option<Vec<i64>>,
}

/// Why a writer-facing slide exists in the source outline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlideKind {
    /// The first heading above the effective slide level starts the title slide.
    Title,
    /// Later headings above the effective slide level start section slides.
    Section,
    /// A heading at the effective slide level starts a titled content slide.
    Content,
    /// Content or a horizontal rule starts a slide without its own heading.
    Untitled,
}

/// Writer-facing view of one slide; source blocks and the document stay intact.
#[derive(Clone, Debug, PartialEq)]
pub struct Slide {
    pub kind: SlideKind,
    /// Header blocks above the slide level that contain this slide.
    pub section_path: Vec<Block>,
    /// Original header block for a section or content slide.
    pub title: Option<Block>,
    /// Body blocks, excluding speaker-note Divs.
    pub blocks: Vec<Block>,
    /// Contents of each top-level Div with the `notes` class, in source order.
    pub notes: Vec<Vec<Block>>,
}

/// Determine Pandoc's implicit slide level: the shallowest header level that
/// is followed by a non-header content block, also inside Divs. Defaults to level 6 if no such
/// header exists. An explicit level, including zero, takes precedence.
pub fn effective_slide_level(document: &Document, explicit: Option<u8>) -> u8 {
    fn shallowest_with_content(blocks: &[Block]) -> i64 {
        blocks
            .iter()
            .enumerate()
            .map(|(index, block)| match block {
                Block::Header(level, _, _) => {
                    let followed_by_content = blocks.get(index + 1).is_some_and(|next| {
                        !matches!(next, Block::Header(_, _, _) | Block::HorizontalRule)
                    });
                    if followed_by_content && *level >= 1 {
                        *level
                    } else {
                        6
                    }
                }
                Block::Div(_, children) => shallowest_with_content(children),
                _ => 6,
            })
            .min()
            .unwrap_or(6)
            .min(6)
    }
    explicit.unwrap_or_else(|| shallowest_with_content(&document.blocks) as u8)
}

/// Split top-level AST blocks into writer-facing slides without mutating the
/// document. Horizontal rules and headers at the effective level start slides;
/// shallower headers start section/title slides and deeper headers remain body
/// content. A `Div` carrying the `notes` class contributes its children to the
/// current slide's notes instead of its body.
pub fn split_into_slides(document: &Document, slide_level: u8) -> Vec<Slide> {
    let mut slides = Vec::new();
    let mut sections: Vec<(i64, Block)> = Vec::new();
    let mut has_title_slide = false;
    let mut current: Option<Slide> = None;

    for block in &document.blocks {
        match block {
            Block::Header(level, attr, title)
                if slide_level > 0 && *level < i64::from(slide_level) =>
            {
                flush_slide(&mut current, &mut slides);
                sections.retain(|(section_level, _)| *section_level < *level);
                let header = Block::Header(*level, attr.clone(), title.clone());
                let section_path = sections
                    .iter()
                    .map(|(_, heading)| heading.clone())
                    .collect();
                sections.push((*level, header.clone()));
                let kind = if has_title_slide {
                    SlideKind::Section
                } else {
                    has_title_slide = true;
                    SlideKind::Title
                };
                current = Some(Slide {
                    kind,
                    section_path,
                    title: Some(header),
                    blocks: Vec::new(),
                    notes: Vec::new(),
                });
            }
            Block::Header(level, attr, title)
                if slide_level > 0 && *level == i64::from(slide_level) =>
            {
                flush_slide(&mut current, &mut slides);
                current = Some(Slide {
                    kind: SlideKind::Content,
                    section_path: sections
                        .iter()
                        .map(|(_, heading)| heading.clone())
                        .collect(),
                    title: Some(Block::Header(*level, attr.clone(), title.clone())),
                    blocks: Vec::new(),
                    notes: Vec::new(),
                });
            }
            Block::HorizontalRule => flush_slide(&mut current, &mut slides),
            Block::Div(attr, notes) if attr.classes.iter().any(|class| class == "notes") => {
                current
                    .get_or_insert_with(|| Slide {
                        kind: SlideKind::Untitled,
                        section_path: sections
                            .iter()
                            .map(|(_, heading)| heading.clone())
                            .collect(),
                        title: None,
                        blocks: Vec::new(),
                        notes: Vec::new(),
                    })
                    .notes
                    .push(notes.clone());
            }
            other => {
                current
                    .get_or_insert_with(|| Slide {
                        kind: SlideKind::Untitled,
                        section_path: sections
                            .iter()
                            .map(|(_, heading)| heading.clone())
                            .collect(),
                        title: None,
                        blocks: Vec::new(),
                        notes: Vec::new(),
                    })
                    .blocks
                    .push(other.clone());
            }
        }
    }
    flush_slide(&mut current, &mut slides);
    slides
}

fn flush_slide(current: &mut Option<Slide>, slides: &mut Vec<Slide>) {
    if let Some(slide) = current.take()
        && (slide.title.is_some() || !slide.blocks.is_empty() || !slide.notes.is_empty())
    {
        slides.push(slide);
    }
}

/// Build an ordered section outline without changing the document.
///
/// Only headings that open document sections take part: those at the top level
/// or inside a `Div`. Each heading level has its own counter, so a skipped
/// level contributes a zero component (`1.0.1`). Without number offsets the
/// shallowest heading is numbered as level 1. Unnumbered headings leave the counters alone. To bound
/// untrusted levels, headings deeper than 1024 levels are unnumbered.
pub fn build_section_outline(document: &Document, numbered: bool) -> Vec<SectionEntry> {
    build_section_outline_with_offset(document, numbered, &[])
}

/// Build a section outline whose counters start from `number_offset`.
pub fn build_section_outline_with_offset(
    document: &Document,
    numbered: bool,
    number_offset: &[i64],
) -> Vec<SectionEntry> {
    let mut entries = Vec::new();
    collect_outline(&document.blocks, &mut entries);
    if numbered {
        let shift = section_level_shift(shallowest_heading(&document.blocks), number_offset);
        let mut counters = number_offset.to_vec();
        for entry in &mut entries {
            if !entry.unnumbered {
                entry.number =
                    advance_section_number(entry.level.saturating_add(shift), &mut counters);
            }
        }
    }
    entries
}

/// What to add to heading levels before numbering them. Numbers start at the
/// shallowest heading unless explicit offsets fix the levels.
pub(crate) fn section_level_shift(shallowest: Option<i64>, number_offset: &[i64]) -> i64 {
    let shift = 1_i64.saturating_sub(shallowest.unwrap_or(1));
    if number_offset.iter().any(|offset| *offset != 0) {
        shift.max(0)
    } else {
        shift
    }
}

/// The shallowest heading level anywhere in the blocks.
pub(crate) fn shallowest_heading(blocks: &[Block]) -> Option<i64> {
    let nested = |blocks: &[Vec<Block>]| {
        blocks
            .iter()
            .filter_map(|blocks| shallowest_heading(blocks))
            .min()
    };
    blocks
        .iter()
        .filter_map(|block| match block {
            Block::Header(level, _, _) => Some(*level),
            Block::Div(_, children) | Block::BlockQuote(children) => shallowest_heading(children),
            Block::Figure(_, _, children) => shallowest_heading(children),
            Block::BulletList(items) | Block::OrderedList(_, items) => nested(items),
            Block::DefinitionList(items) => items
                .iter()
                .filter_map(|(_, definitions)| nested(definitions))
                .min(),
            _ => None,
        })
        .min()
}

/// Attribute that carries a heading's section number to a writer.
const SECTION_NUMBER_ATTRIBUTE: &str = "data-number";

/// The number that [`annotate_section_numbers`] gave a heading.
pub fn section_number(attr: &folio_core::model::Attr) -> Option<&str> {
    attr.key_values
        .iter()
        .rev()
        .find(|(name, _)| name == SECTION_NUMBER_ATTRIBUTE)
        .map(|(_, number)| number.as_str())
}

/// Record each section number as a `data-number` attribute on its heading.
pub fn annotate_section_numbers(document: &Document, number_offset: &[i64]) -> Document {
    let entries = build_section_outline_with_offset(document, true, number_offset);
    let mut output = document.clone();
    annotate_blocks(&mut output.blocks, &mut entries.iter());
    output
}

fn annotate_blocks(blocks: &mut [Block], entries: &mut std::slice::Iter<'_, SectionEntry>) {
    for block in blocks {
        match block {
            Block::Header(_, attr, _) => {
                if let Some(number) = entries.next().and_then(|entry| entry.number.as_ref()) {
                    attr.key_values
                        .push((SECTION_NUMBER_ATTRIBUTE.into(), number_text(number)));
                }
            }
            Block::Div(_, children) => annotate_blocks(children, entries),
            _ => {}
        }
    }
}

pub(crate) fn number_text(number: &[i64]) -> String {
    number
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

/// Annotate headings and put each number in a leading `header-section-number`
/// span, the form HTML output uses.
pub fn number_sections(document: &Document, number_offset: &[i64]) -> Document {
    let mut output = annotate_section_numbers(document, number_offset);
    insert_number_spans(&mut output.blocks);
    output
}

fn insert_number_spans(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Header(_, attr, title) => {
                if let Some(number) = section_number(attr) {
                    let mut span = folio_core::model::Attr::empty();
                    span.classes.push("header-section-number".into());
                    let number = Inline::Span(span, vec![Inline::Str(number.to_owned())]);
                    title.splice(0..0, [number, Inline::Space]);
                }
            }
            Block::Div(_, children) => insert_number_spans(children),
            _ => {}
        }
    }
}

/// Render the outline as nested document-model lists for a writer to project.
///
/// Headings without identifiers remain visible but are not given invented link
/// targets. An empty outline has no TOC node.
pub fn outline_to_toc(entries: &[SectionEntry]) -> Option<Block> {
    (!entries.is_empty()).then(|| Block::BulletList(toc_items(entries)))
}

/// Resolve fragment links written with a heading title to that heading's ID.
///
/// Run after header identifier assignment. Only fragment links whose target
/// slug matches a titled heading with an ID are changed; exact IDs and links
/// without a match remain untouched. When titles repeat, the first heading is
/// used, matching sequential anchor allocation for duplicate headings.
pub fn resolve_internal_links(document: &Document) -> Document {
    let mut resolved = document.clone();
    let mut identifiers = HashSet::new();
    let mut aliases = HashMap::new();
    collect_heading_aliases(&resolved.blocks, &mut identifiers, &mut aliases);
    resolve_blocks(&mut resolved.blocks, &identifiers, &aliases);
    resolved
}

fn collect_heading_aliases(
    blocks: &[Block],
    identifiers: &mut HashSet<String>,
    aliases: &mut HashMap<String, String>,
) {
    for block in blocks {
        match block {
            Block::Header(_, attr, title) if !attr.identifier.is_empty() => {
                identifiers.insert(attr.identifier.clone());
                let mut text = String::new();
                inline_text(title, &mut text);
                let alias = slug(&text, false);
                if !alias.is_empty() {
                    aliases
                        .entry(alias)
                        .or_insert_with(|| attr.identifier.clone());
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                collect_heading_aliases(children, identifiers, aliases);
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    collect_heading_aliases(item, identifiers, aliases);
                }
            }
            Block::DefinitionList(items) => {
                for (_, definitions) in items {
                    for definition in definitions {
                        collect_heading_aliases(definition, identifiers, aliases);
                    }
                }
            }
            Block::Figure(_, _, children) => {
                collect_heading_aliases(children, identifiers, aliases);
            }
            Block::Table(table) => {
                for row in table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
                    )
                    .chain(table.foot.rows.iter())
                {
                    for cell in &row.cells {
                        collect_heading_aliases(&cell.blocks, identifiers, aliases);
                    }
                }
            }
            Block::Header(_, _, _)
            | Block::Plain(_)
            | Block::Para(_)
            | Block::LineBlock(_)
            | Block::CodeBlock(_, _)
            | Block::RawBlock(_, _)
            | Block::HorizontalRule => {}
        }
    }
}

fn resolve_blocks(
    blocks: &mut [Block],
    identifiers: &HashSet<String>,
    aliases: &HashMap<String, String>,
) {
    for block in blocks {
        match block {
            Block::Header(_, _, inlines) | Block::Plain(inlines) | Block::Para(inlines) => {
                resolve_inlines(inlines, identifiers, aliases);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    resolve_inlines(line, identifiers, aliases);
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                resolve_blocks(children, identifiers, aliases);
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    resolve_blocks(item, identifiers, aliases);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    resolve_inlines(term, identifiers, aliases);
                    for definition in definitions {
                        resolve_blocks(definition, identifiers, aliases);
                    }
                }
            }
            Block::Figure(_, caption, children) => {
                resolve_caption(caption, identifiers, aliases);
                resolve_blocks(children, identifiers, aliases);
            }
            Block::Table(table) => {
                resolve_caption(&mut table.caption, identifiers, aliases);
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        resolve_blocks(&mut cell.blocks, identifiers, aliases);
                    }
                }
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
}

fn resolve_caption(
    caption: &mut Caption,
    identifiers: &HashSet<String>,
    aliases: &HashMap<String, String>,
) {
    if let Some(short) = &mut caption.short {
        resolve_inlines(short, identifiers, aliases);
    }
    resolve_blocks(&mut caption.long, identifiers, aliases);
}

fn resolve_inlines(
    inlines: &mut [Inline],
    identifiers: &HashSet<String>,
    aliases: &HashMap<String, String>,
) {
    for inline in inlines {
        match inline {
            Inline::Link(_, children, target) => {
                if let Some(fragment) = target.url.strip_prefix('#')
                    && !identifiers.contains(fragment)
                    && let Some(identifier) = aliases.get(&slug(fragment, false))
                {
                    target.url = format!("#{identifier}");
                }
                resolve_inlines(children, identifiers, aliases);
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Image(_, children, _) => resolve_inlines(children, identifiers, aliases),
            Inline::Cite(citations, children) => {
                resolve_inlines(children, identifiers, aliases);
                for citation in citations {
                    resolve_inlines(&mut citation.prefix, identifiers, aliases);
                    resolve_inlines(&mut citation.suffix, identifiers, aliases);
                }
            }
            Inline::Note(blocks) => resolve_blocks(blocks, identifiers, aliases),
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
}

fn toc_items(entries: &[SectionEntry]) -> Vec<Vec<Block>> {
    let mut items = Vec::new();
    let mut index = 0;
    while index < entries.len() {
        let entry = &entries[index];
        let mut next = index + 1;
        while next < entries.len() && entries[next].level > entry.level {
            next += 1;
        }
        let mut label = Vec::new();
        if let Some(number) = &entry.number
            && !number.is_empty()
        {
            label.push(Inline::Str(
                number
                    .iter()
                    .map(i64::to_string)
                    .collect::<Vec<_>>()
                    .join("."),
            ));
            label.push(Inline::Space);
        }
        if entry.identifier.is_empty() {
            label.extend(entry.title.clone());
        } else {
            label.push(Inline::Link(
                folio_core::model::Attr::empty(),
                entry.title.clone(),
                folio_core::model::Target {
                    url: format!("#{}", entry.identifier),
                    title: String::new(),
                },
            ));
        }
        let mut item = vec![Block::Plain(label)];
        let children = toc_items(&entries[index + 1..next]);
        if !children.is_empty() {
            item.push(Block::BulletList(children));
        }
        items.push(item);
        index = next;
    }
    items
}

fn collect_outline(blocks: &[Block], entries: &mut Vec<SectionEntry>) {
    for block in blocks {
        match block {
            Block::Header(level, attr, title) => entries.push(SectionEntry {
                level: *level,
                identifier: attr.identifier.clone(),
                title: title.clone(),
                unnumbered: attr.classes.iter().any(|class| class == "unnumbered"),
                number: None,
            }),
            Block::Div(_, children) => collect_outline(children, entries),
            _ => {}
        }
    }
}

const MAX_SECTION_NUMBER_DEPTH: usize = 1024;

pub(crate) fn advance_section_number(level: i64, counters: &mut Vec<i64>) -> Option<Vec<i64>> {
    let depth = usize::try_from(level)
        .ok()
        .filter(|depth| (1..=MAX_SECTION_NUMBER_DEPTH).contains(depth))?;
    counters.resize(depth, 0);
    let last = counters.last_mut()?;
    *last = last.saturating_add(1);
    Some(counters.clone())
}

/// Assign generated IDs to headers while preserving explicit IDs.
///
/// IDs are allocated in document order, including headers nested in notes,
/// lists, figures, and table cells, so all downstream writers see one stable
/// identity map rather than generating IDs independently.
pub fn assign_header_ids(document: &Document, options: IdentifierOptions) -> Document {
    let mut output = document.clone();
    let mut used = HashSet::<String>::new();
    assign_blocks(&mut output.blocks, options, &mut used);
    output
}

/// Shift header levels recursively without changing IDs or mutating the source.
///
/// Pandoc turns headings shifted below level 1 into paragraphs; positive levels
/// above 6 are retained. Arithmetic saturates to avoid overflow on hostile
/// `shift_by` values.
pub fn shift_header_levels(document: &Document, shift_by: i64) -> Document {
    let mut output = document.clone();
    shift_blocks(&mut output.blocks, shift_by);
    output
}

fn shift_blocks(blocks: &mut Vec<Block>, shift_by: i64) {
    for block in blocks {
        match block {
            Block::Header(level, _, inlines) => {
                let shifted = level.saturating_add(shift_by);
                if shifted < 1 {
                    let mut children = std::mem::take(inlines);
                    shift_inlines(&mut children, shift_by);
                    *block = Block::Para(children);
                } else {
                    *level = shifted;
                    shift_inlines(inlines, shift_by);
                }
            }
            Block::Plain(inlines) | Block::Para(inlines) => shift_inlines(inlines, shift_by),
            Block::LineBlock(lines) => {
                for line in lines {
                    shift_inlines(line, shift_by);
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                shift_blocks(children, shift_by);
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    shift_blocks(item, shift_by);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    shift_inlines(term, shift_by);
                    for definition in definitions {
                        shift_blocks(definition, shift_by);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                shift_caption(caption, shift_by);
                shift_blocks(content, shift_by);
            }
            Block::Table(table) => {
                shift_caption(&mut table.caption, shift_by);
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        shift_blocks(&mut cell.blocks, shift_by);
                    }
                }
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
}

fn shift_caption(caption: &mut Caption, shift_by: i64) {
    if let Some(short) = &mut caption.short {
        shift_inlines(short, shift_by);
    }
    shift_blocks(&mut caption.long, shift_by);
}

fn shift_inlines(inlines: &mut [Inline], shift_by: i64) {
    for inline in inlines {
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
            | Inline::Image(_, children, _) => shift_inlines(children, shift_by),
            Inline::Cite(citations, children) => {
                shift_inlines(children, shift_by);
                for citation in citations {
                    shift_inlines(&mut citation.prefix, shift_by);
                    shift_inlines(&mut citation.suffix, shift_by);
                }
            }
            Inline::Note(blocks) => shift_blocks(blocks, shift_by),
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
}

fn assign_blocks(blocks: &mut [Block], options: IdentifierOptions, used: &mut HashSet<String>) {
    for block in blocks {
        match block {
            Block::Header(_, attr, inlines) => {
                if !attr.identifier.is_empty() {
                    used.insert(attr.identifier.clone());
                } else if options.enabled {
                    let base = crate::tiki::identifiers::inline_list_to_identifier(
                        crate::tiki::identifiers::IdentifierOptions {
                            auto: true,
                            gfm: options.gfm,
                            ascii: options.ascii_only,
                        },
                        inlines,
                    );
                    let base = if base.is_empty() { "section" } else { &base };
                    attr.identifier = unique_identifier(base, used);
                }
                assign_inlines(inlines, options, used);
            }
            Block::Plain(inlines) | Block::Para(inlines) => assign_inlines(inlines, options, used),
            Block::LineBlock(lines) => {
                for line in lines {
                    assign_inlines(line, options, used);
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                assign_blocks(children, options, used);
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    assign_blocks(item, options, used);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    assign_inlines(term, options, used);
                    for definition in definitions {
                        assign_blocks(definition, options, used);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                assign_caption(caption, options, used);
                assign_blocks(content, options, used);
            }
            Block::Table(table) => {
                assign_caption(&mut table.caption, options, used);
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        assign_blocks(&mut cell.blocks, options, used);
                    }
                }
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
}

fn assign_caption(caption: &mut Caption, options: IdentifierOptions, used: &mut HashSet<String>) {
    if let Some(short) = &mut caption.short {
        assign_inlines(short, options, used);
    }
    assign_blocks(&mut caption.long, options, used);
}

fn assign_inlines(inlines: &mut [Inline], options: IdentifierOptions, used: &mut HashSet<String>) {
    for inline in inlines {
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
            | Inline::Image(_, children, _) => assign_inlines(children, options, used),
            Inline::Cite(citations, children) => {
                assign_inlines(children, options, used);
                for citation in citations {
                    assign_inlines(&mut citation.prefix, options, used);
                    assign_inlines(&mut citation.suffix, options, used);
                }
            }
            Inline::Note(blocks) => assign_blocks(blocks, options, used),
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
}

fn inline_text(inlines: &[Inline], output: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                output.push_str(text)
            }
            Inline::Space => output.push(' '),
            Inline::SoftBreak | Inline::LineBreak => output.push('\n'),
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
            | Inline::Image(_, children, _)
            | Inline::Cite(_, children) => inline_text(children, output),
            Inline::RawInline(_, text) => output.push_str(text),
            Inline::Note(_) => {}
        }
    }
}

/// Deepest section that writers with container sections will nest.
const MAX_CONTAINER_DEPTH: i64 = 512;

/// Blocks for writers whose sections are containers. Heading levels become
/// depths below the top-level division, counted from the shallowest heading
/// anywhere in the document. Headings that cannot open a section, because they
/// sit in a list, quotation, figure, table or note, are dropped, as Pandoc's
/// XML writers do.
pub(crate) fn section_blocks(
    document: &Document,
    division: crate::registry::TopLevelDivision,
) -> Result<Vec<Block>, String> {
    fn set_depths(blocks: &mut [Block], depth: &impl Fn(i64) -> i64) -> Result<(), String> {
        for block in blocks {
            match block {
                Block::Header(level, _, _) => {
                    *level = depth(*level);
                    if *level > MAX_CONTAINER_DEPTH {
                        return Err(format!(
                            "section nesting exceeds {MAX_CONTAINER_DEPTH} levels"
                        ));
                    }
                }
                Block::Div(_, children) => set_depths(children, depth)?,
                _ => {}
            }
        }
        Ok(())
    }
    let mut blocks = document.blocks.clone();
    let mut unsectioned = UnsectionedHeadings {
        shallowest: i64::MAX,
    };
    unsectioned.drop_below(&mut blocks);
    set_depths(&mut blocks, &|level| {
        division.depth(
            level
                .saturating_sub(unsectioned.shallowest)
                .saturating_add(1),
        )
    })?;
    Ok(blocks)
}

/// Removes headings that cannot open a section, noting the shallowest level
/// among all headings on the way.
struct UnsectionedHeadings {
    shallowest: i64,
}

impl UnsectionedHeadings {
    /// Visit blocks whose own headings do open sections.
    fn drop_below(&mut self, blocks: &mut [Block]) {
        for block in blocks {
            match block {
                Block::Header(level, _, title) => {
                    self.shallowest = self.shallowest.min(*level);
                    self.inlines(title);
                }
                Block::Div(_, children) => self.drop_below(children),
                other => self.contents(other),
            }
        }
    }

    fn drop(&mut self, blocks: &mut Vec<Block>) {
        blocks.retain(|block| {
            if let Block::Header(level, _, _) = block {
                self.shallowest = self.shallowest.min(*level);
                return false;
            }
            true
        });
        for block in blocks {
            self.contents(block);
        }
    }

    fn contents(&mut self, block: &mut Block) {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                self.inlines(inlines);
            }
            Block::LineBlock(lines) => lines.iter_mut().for_each(|line| self.inlines(line)),
            Block::Div(_, children) | Block::BlockQuote(children) => self.drop(children),
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                items.iter_mut().for_each(|item| self.drop(item));
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    self.inlines(term);
                    definitions
                        .iter_mut()
                        .for_each(|definition| self.drop(definition));
                }
            }
            Block::Figure(_, caption, content) => {
                self.caption(caption);
                self.drop(content);
            }
            Block::Table(table) => {
                self.caption(&mut table.caption);
                let bodies = table
                    .bodies
                    .iter_mut()
                    .flat_map(|body| body.intermediate_head.iter_mut().chain(&mut body.body_rows));
                table
                    .head
                    .rows
                    .iter_mut()
                    .chain(bodies)
                    .chain(&mut table.foot.rows)
                    .flat_map(|row| &mut row.cells)
                    .for_each(|cell| self.drop(&mut cell.blocks));
            }
            Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
        }
    }

    fn caption(&mut self, caption: &mut Caption) {
        if let Some(short) = &mut caption.short {
            self.inlines(short);
        }
        self.drop(&mut caption.long);
    }

    fn inlines(&mut self, inlines: &mut [Inline]) {
        for inline in inlines {
            match inline {
                Inline::Note(blocks) => self.drop(blocks),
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
                | Inline::Image(_, children, _)
                | Inline::Cite(_, children) => self.inlines(children),
                _ => {}
            }
        }
    }
}

/// Text of a title without markup, on one line.
pub(crate) fn plain_text(inlines: &[Inline]) -> String {
    let mut output = String::new();
    inline_text(inlines, &mut output);
    output.replace('\n', " ")
}

fn unique_identifier(base: &str, used: &mut HashSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }

    let mut suffix = 1usize;
    loop {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn slug(label: &str, ascii_only: bool) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;
    for character in label.chars() {
        if ascii_only && !character.is_ascii() {
            continue;
        }
        if character.is_alphanumeric() || character == '_' || character == '.' {
            if pending_dash && !slug.is_empty() {
                slug.push('-');
            }
            slug.extend(character.to_lowercase());
            pending_dash = false;
        } else if character.is_whitespace() || character == '-' {
            pending_dash = true;
        }
    }
    slug
}

#[cfg(test)]
mod tests {
    use super::{
        IdentifierOptions, SlideKind, assign_header_ids, build_section_outline,
        build_section_outline_with_offset, effective_slide_level, outline_to_toc,
        resolve_internal_links, shift_header_levels, split_into_slides,
    };
    use folio_core::model::{Attr, Block, Document, Inline};

    #[test]
    fn implicit_slide_level_uses_the_shallowest_heading_followed_by_content() {
        let document = Document {
            blocks: vec![
                Block::Header(1, Attr::empty(), vec![Inline::Str("Section".into())]),
                Block::Header(2, Attr::empty(), vec![Inline::Str("Slide".into())]),
                Block::Para(vec![Inline::Str("Content".into())]),
                Block::Header(1, Attr::empty(), vec![Inline::Str("Next section".into())]),
                Block::Header(2, Attr::empty(), vec![Inline::Str("Next slide".into())]),
                Block::Para(vec![Inline::Str("Section body".into())]),
            ],
            ..Document::empty()
        };
        assert_eq!(effective_slide_level(&document, None), 2);
        assert_eq!(effective_slide_level(&document, Some(0)), 0);
        assert_eq!(effective_slide_level(&Document::empty(), None), 6);
    }

    #[test]
    fn slide_split_keeps_sections_notes_nested_headings_and_cross_slide_links() {
        let notes = Block::Div(
            Attr {
                classes: vec!["notes".into()],
                ..Attr::empty()
            },
            vec![Block::Para(vec![Inline::Str("Presenter note".into())])],
        );
        let link = Inline::Link(
            Attr::empty(),
            vec![Inline::Str("next".into())],
            folio_core::model::Target {
                url: "#second".into(),
                title: String::new(),
            },
        );
        let document = Document {
            blocks: vec![
                Block::Header(1, Attr::empty(), vec![Inline::Str("Course".into())]),
                Block::Para(vec![Inline::Str("Introduction".into())]),
                Block::Header(
                    2,
                    Attr {
                        identifier: "first".into(),
                        ..Attr::empty()
                    },
                    vec![Inline::Str("First".into())],
                ),
                Block::Para(vec![Inline::Str("See".into()), Inline::Space, link]),
                notes.clone(),
                Block::Header(3, Attr::empty(), vec![Inline::Str("Nested".into())]),
                Block::HorizontalRule,
                Block::Header(1, Attr::empty(), vec![Inline::Str("Next section".into())]),
                Block::Header(
                    2,
                    Attr {
                        identifier: "second".into(),
                        ..Attr::empty()
                    },
                    vec![Inline::Str("Second".into())],
                ),
                Block::Para(vec![Inline::Str("Last slide".into())]),
            ],
            ..Document::empty()
        };
        let original = document.clone();
        let slides = split_into_slides(&document, 2);
        assert_eq!(document, original);
        assert_eq!(slides.len(), 4);
        assert_eq!(slides[0].kind, SlideKind::Title);
        assert!(matches!(&slides[0].title, Some(Block::Header(1, _, _))));
        assert_eq!(slides[0].blocks.len(), 1);
        assert_eq!(slides[1].kind, SlideKind::Content);
        assert!(matches!(
            &slides[1].title,
            Some(Block::Header(2, attr, _)) if attr.identifier == "first"
        ));
        assert_eq!(slides[1].section_path.len(), 1);
        assert_eq!(
            slides[1].notes,
            match notes {
                Block::Div(_, children) => vec![children],
                _ => unreachable!(),
            }
        );
        assert_eq!(slides[1].blocks.len(), 2);
        assert!(matches!(&slides[1].blocks[0], Block::Para(inlines)
            if matches!(&inlines[2], Inline::Link(_, _, target) if target.url == "#second")));
        assert!(matches!(&slides[1].blocks[1], Block::Header(3, _, _)));
        assert_eq!(slides[2].kind, SlideKind::Section);
        assert!(matches!(&slides[2].title, Some(Block::Header(1, _, _))));
        assert_eq!(slides[3].kind, SlideKind::Content);
        assert!(matches!(
            &slides[3].title,
            Some(Block::Header(2, attr, _)) if attr.identifier == "second"
        ));
        assert_eq!(slides[3].notes, Vec::<Vec<Block>>::new());
    }

    #[test]
    fn level_zero_disables_header_splits_but_horizontal_rules_still_split() {
        let document = Document {
            blocks: vec![
                Block::Header(1, Attr::empty(), vec![Inline::Str("One".into())]),
                Block::Para(vec![Inline::Str("Body".into())]),
                Block::HorizontalRule,
                Block::Header(1, Attr::empty(), vec![Inline::Str("Two".into())]),
            ],
            ..Document::empty()
        };
        let slides = split_into_slides(&document, 0);
        assert_eq!(slides.len(), 2);
        assert_eq!(slides[0].kind, SlideKind::Untitled);
        assert_eq!(slides[0].blocks.len(), 2);
        assert_eq!(slides[1].blocks.len(), 1);
    }

    #[test]
    fn generated_header_ids_are_ordered_nested_unicode_and_non_mutating() {
        let mut document = Document::empty();
        document.blocks.extend([
            Block::Header(1, Attr::empty(), vec![Inline::Str("Repeated".into())]),
            Block::Header(
                1,
                Attr {
                    identifier: "repeated".into(),
                    ..Attr::empty()
                },
                vec![Inline::Str("Explicit duplicate".into())],
            ),
            Block::Header(1, Attr::empty(), vec![Inline::Str("Repeated".into())]),
            Block::Header(1, Attr::empty(), vec![Inline::Str("Crème brûlée".into())]),
            Block::Div(
                Attr::empty(),
                vec![Block::Header(
                    2,
                    Attr::empty(),
                    vec![Inline::Str("Nested section".into())],
                )],
            ),
        ]);

        let transformed = assign_header_ids(
            &document,
            IdentifierOptions {
                enabled: true,
                gfm: false,
                ascii_only: false,
            },
        );
        let ids = transformed
            .blocks
            .iter()
            .map(|block| match block {
                Block::Header(_, attr, _) => attr.identifier.as_str(),
                Block::Div(_, children) => match &children[0] {
                    Block::Header(_, attr, _) => attr.identifier.as_str(),
                    _ => unreachable!(),
                },
                _ => unreachable!(),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            ids,
            [
                "repeated",
                "repeated",
                "repeated-1",
                "crème-brûlée",
                "nested-section"
            ]
        );
        assert!(
            matches!(&document.blocks[0], Block::Header(_, attr, _) if attr.identifier.is_empty())
        );
    }

    #[test]
    fn generated_empty_slugs_use_pandoc_section_fallback() {
        // Pandoc 3.14's ascii_identifiers oracle maps repeated 東京 headings to
        // section and section-1; emoji transliteration is not tested here.
        let document = Document {
            blocks: vec![
                Block::Header(1, Attr::empty(), vec![Inline::Str("東京".into())]),
                Block::Header(1, Attr::empty(), vec![Inline::Str("東京".into())]),
            ],
            ..Document::empty()
        };
        let transformed = assign_header_ids(
            &document,
            IdentifierOptions {
                enabled: true,
                gfm: false,
                ascii_only: true,
            },
        );
        let ids = transformed
            .blocks
            .iter()
            .map(|block| match block {
                Block::Header(_, attr, _) => attr.identifier.as_str(),
                _ => unreachable!(),
            })
            .collect::<Vec<_>>();
        assert_eq!(ids, ["section", "section-1"]);
    }

    #[test]
    fn default_identifiers_strip_to_the_first_letter_and_gfm_keeps_digits() {
        // Pandoc 3.14 maps "42 Cats" to cats under auto_identifiers and to
        // 42-cats under gfm_auto_identifiers, even when both are enabled.
        let document = Document {
            blocks: vec![Block::Header(
                1,
                Attr::empty(),
                vec![
                    Inline::Str("42".into()),
                    Inline::Space,
                    Inline::Str("Cats".into()),
                ],
            )],
            ..Document::empty()
        };
        let id = |options: IdentifierOptions| {
            assign_header_ids(&document, options)
                .blocks
                .iter()
                .map(|block| match block {
                    Block::Header(_, attr, _) => attr.identifier.as_str(),
                    _ => unreachable!(),
                })
                .collect::<Vec<_>>()[0]
                .to_owned()
        };
        assert_eq!(
            id(IdentifierOptions {
                enabled: true,
                gfm: false,
                ascii_only: false
            }),
            "cats"
        );
        assert_eq!(
            id(IdentifierOptions {
                enabled: true,
                gfm: true,
                ascii_only: false
            }),
            "42-cats"
        );
    }

    #[test]
    fn generated_ids_skip_suffixes_reserved_by_explicit_ids() {
        let document = Document {
            blocks: vec![
                Block::Header(
                    1,
                    Attr {
                        identifier: "topic-1".into(),
                        ..Attr::empty()
                    },
                    vec![Inline::Str("Authored".into())],
                ),
                Block::Header(1, Attr::empty(), vec![Inline::Str("Topic".into())]),
                Block::Header(1, Attr::empty(), vec![Inline::Str("Topic".into())]),
            ],
            ..Document::empty()
        };

        let transformed = assign_header_ids(
            &document,
            IdentifierOptions {
                enabled: true,
                gfm: false,
                ascii_only: false,
            },
        );
        let ids = transformed
            .blocks
            .iter()
            .map(|block| match block {
                Block::Header(_, attr, _) => attr.identifier.as_str(),
                _ => unreachable!(),
            })
            .collect::<Vec<_>>();
        assert_eq!(ids, ["topic-1", "topic", "topic-2"]);
    }

    #[test]
    fn header_shifts_recurse_and_turn_levels_below_one_into_paragraphs() {
        let document = Document {
            blocks: vec![
                Block::Header(
                    1,
                    Attr {
                        identifier: "too-low".into(),
                        ..Attr::empty()
                    },
                    vec![Inline::Str("Now a paragraph".into())],
                ),
                Block::Div(
                    Attr::empty(),
                    vec![Block::Header(
                        2,
                        Attr {
                            identifier: "nested".into(),
                            ..Attr::empty()
                        },
                        vec![Inline::Str("Shifted".into())],
                    )],
                ),
                Block::Para(vec![Inline::Note(vec![Block::Header(
                    3,
                    Attr::empty(),
                    vec![Inline::Str("In a note".into())],
                )])]),
            ],
            ..Document::empty()
        };

        let shifted = shift_header_levels(&document, -1);
        assert!(matches!(
            &shifted.blocks[0],
            Block::Para(inlines) if inlines == &[Inline::Str("Now a paragraph".into())]
        ));
        assert!(matches!(
            &shifted.blocks[1],
            Block::Div(_, children) if matches!(&children[0], Block::Header(1, attr, _) if attr.identifier == "nested")
        ));
        assert!(matches!(
            &shifted.blocks[2],
            Block::Para(inlines) if matches!(&inlines[0], Inline::Note(blocks) if matches!(&blocks[0], Block::Header(2, _, _)))
        ));
        assert!(matches!(
            &document.blocks[0],
            Block::Header(1, attr, _) if attr.identifier == "too-low"
        ));
    }

    #[test]
    fn section_outline_keeps_order_and_numbers_skipped_levels() {
        let document = Document {
            blocks: vec![
                Block::Header(2, Attr::empty(), vec![Inline::Str("Start".into())]),
                Block::Div(
                    Attr::empty(),
                    vec![Block::Header(
                        4,
                        Attr {
                            identifier: "deep".into(),
                            ..Attr::empty()
                        },
                        vec![Inline::Str("Skipped levels".into())],
                    )],
                ),
                Block::Header(2, Attr::empty(), vec![Inline::Str("Next".into())]),
                Block::Header(3, Attr::empty(), vec![Inline::Str("Child".into())]),
            ],
            ..Document::empty()
        };

        let outline = build_section_outline(&document, true);
        assert_eq!(outline.len(), 4);
        assert_eq!(outline[0].number, Some(vec![0, 1]));
        assert_eq!(outline[1].number, Some(vec![0, 1, 0, 1]));
        assert_eq!(outline[1].identifier, "deep");
        assert_eq!(outline[2].number, Some(vec![0, 2]));
        assert_eq!(outline[3].number, Some(vec![0, 2, 1]));
        assert_eq!(build_section_outline(&document, false)[0].number, None);
        assert!(
            matches!(&document.blocks[1], Block::Div(_, children) if matches!(&children[0], Block::Header(4, _, _)))
        );

        let toc = outline_to_toc(&outline).unwrap();
        assert!(matches!(
            toc,
            Block::BulletList(ref roots)
                if roots.len() == 2
                    && matches!(&roots[0][1], Block::BulletList(children) if children.len() == 1)
                    && matches!(&roots[0][0], Block::Plain(inlines)
                        if matches!(&inlines[0], Inline::Str(number) if number == "0.1")
                            && matches!(&inlines[2], Inline::Str(title) if title == "Start"))
                    && matches!(&roots[0][1], Block::BulletList(children)
                        if matches!(&children[0][0], Block::Plain(inlines)
                            if matches!(&inlines[0], Inline::Str(number) if number == "0.1.0.1")
                                && matches!(&inlines[2], Inline::Link(_, _, target) if target.url == "#deep")))
        ));
        assert!(outline_to_toc(&[]).is_none());
    }

    /// Values observed with Pandoc 3.14 `-t html --number-offset`.
    #[test]
    fn section_numbers_follow_offsets_unnumbered_headings_and_nesting() {
        let header = |level: i64, class: &str| {
            let mut attr = Attr::empty();
            if !class.is_empty() {
                attr.classes.push(class.into());
            }
            Block::Header(level, attr, vec![Inline::Str("x".into())])
        };
        let numbers = |blocks: Vec<Block>, offset: &[i64]| {
            let document = Document {
                blocks,
                ..Document::empty()
            };
            build_section_outline_with_offset(&document, true, offset)
                .iter()
                .map(|entry| entry.number.as_deref().map(super::number_text))
                .collect::<Vec<_>>()
        };
        let some = |text: &str| Some(text.to_owned());
        let blocks = vec![
            header(2, ""),
            header(1, "unnumbered"),
            header(2, ""),
            header(3, ""),
            header(4, "unnumbered"),
            header(5, ""),
        ];
        assert_eq!(
            numbers(blocks.clone(), &[]),
            [
                some("0.1"),
                None,
                some("0.2"),
                some("0.2.1"),
                None,
                some("0.2.1.0.1")
            ]
        );
        assert_eq!(
            numbers(blocks, &[2, 3])[..3],
            [some("2.4"), None, some("2.5")]
        );
        assert_eq!(
            numbers(vec![header(0, ""), header(2, "")], &[]),
            [some("1"), some("1.0.1")]
        );
        // Headings in lists and quotations do not open sections.
        assert_eq!(
            numbers(
                vec![
                    Block::BulletList(vec![vec![header(1, "")]]),
                    Block::BlockQuote(vec![header(1, "")]),
                    header(1, ""),
                ],
                &[]
            ),
            [some("1")]
        );
    }

    #[test]
    fn section_outline_bounds_pathological_level_gaps() {
        let document = Document {
            blocks: vec![
                Block::Header(1, Attr::empty(), vec![Inline::Str("Start".into())]),
                Block::Header(
                    i64::MAX,
                    Attr::empty(),
                    vec![Inline::Str("Pathological level".into())],
                ),
                Block::Header(1, Attr::empty(), vec![Inline::Str("Restart".into())]),
            ],
            ..Document::empty()
        };

        let outline = build_section_outline(&document, true);
        assert_eq!(outline[0].number, Some(vec![1]));
        assert_eq!(outline[1].number, None);
        assert_eq!(outline[2].number, Some(vec![2]));
    }

    #[test]
    fn internal_links_resolve_heading_titles_without_changing_exact_or_missing_ids() {
        let document = Document {
            blocks: vec![
                Block::Header(
                    1,
                    Attr {
                        identifier: "custom-section".into(),
                        ..Attr::empty()
                    },
                    vec![Inline::Str("Cross References".into())],
                ),
                Block::Header(
                    1,
                    Attr {
                        identifier: "cross-references".into(),
                        ..Attr::empty()
                    },
                    vec![Inline::Str("Not the Same".into())],
                ),
                Block::Para(vec![
                    Inline::Link(
                        Attr::empty(),
                        vec![Inline::Str("title".into())],
                        folio_core::model::Target {
                            url: "#Cross References".into(),
                            title: String::new(),
                        },
                    ),
                    Inline::Space,
                    Inline::Link(
                        Attr::empty(),
                        vec![Inline::Str("exact".into())],
                        folio_core::model::Target {
                            url: "#custom-section".into(),
                            title: String::new(),
                        },
                    ),
                    Inline::Space,
                    Inline::Link(
                        Attr::empty(),
                        vec![Inline::Str("alias collides with id".into())],
                        folio_core::model::Target {
                            url: "#cross-references".into(),
                            title: String::new(),
                        },
                    ),
                    Inline::Space,
                    Inline::Link(
                        Attr::empty(),
                        vec![Inline::Str("missing".into())],
                        folio_core::model::Target {
                            url: "#not-found".into(),
                            title: String::new(),
                        },
                    ),
                ]),
            ],
            ..Document::empty()
        };

        let resolved = resolve_internal_links(&document);
        let Block::Para(inlines) = &resolved.blocks[2] else {
            panic!("expected paragraph");
        };
        assert!(
            matches!(&inlines[0], Inline::Link(_, _, target) if target.url == "#custom-section")
        );
        assert!(
            matches!(&inlines[2], Inline::Link(_, _, target) if target.url == "#custom-section")
        );
        assert!(
            matches!(&inlines[4], Inline::Link(_, _, target) if target.url == "#cross-references")
        );
        assert!(matches!(&inlines[6], Inline::Link(_, _, target) if target.url == "#not-found"));
        assert!(matches!(&document.blocks[2], Block::Para(original)
            if matches!(&original[0], Inline::Link(_, _, target) if target.url == "#Cross References")));
    }

    #[test]
    fn encoded_fragment_is_not_confused_with_a_digit_leading_heading() {
        let document = Document {
            blocks: vec![
                Block::Header(
                    1,
                    Attr {
                        identifier: "cats".into(),
                        ..Attr::empty()
                    },
                    vec![Inline::Str("Cats".into())],
                ),
                Block::Header(
                    1,
                    Attr {
                        identifier: "42-cats".into(),
                        ..Attr::empty()
                    },
                    vec![
                        Inline::Str("42".into()),
                        Inline::Space,
                        Inline::Str("Cats".into()),
                    ],
                ),
                Block::Para(vec![Inline::Link(
                    Attr::empty(),
                    vec![Inline::Str("link".into())],
                    folio_core::model::Target {
                        url: "#42%20Cats".into(),
                        title: String::new(),
                    },
                )]),
            ],
            ..Document::empty()
        };
        let resolved = resolve_internal_links(&document);
        assert!(matches!(&resolved.blocks[2], Block::Para(inlines)
            if matches!(&inlines[0], Inline::Link(_, _, target) if target.url == "#42%20Cats")));
    }

    #[test]
    fn shifting_headers_above_level_six_is_not_clamped() {
        let document = Document {
            blocks: vec![Block::Header(
                6,
                Attr::empty(),
                vec![Inline::Str("Deep".into())],
            )],
            ..Document::empty()
        };
        let shifted = shift_header_levels(&document, 2);
        assert!(matches!(&shifted.blocks[0], Block::Header(8, _, _)));
    }

    #[test]
    fn disabled_identifier_generation_preserves_only_explicit_ids() {
        let document = Document {
            blocks: vec![
                Block::Header(1, Attr::empty(), vec![Inline::Str("No ID".into())]),
                Block::Header(
                    1,
                    Attr {
                        identifier: "authored".into(),
                        ..Attr::empty()
                    },
                    vec![Inline::Str("Authored".into())],
                ),
            ],
            ..Document::empty()
        };
        let output = assign_header_ids(&document, IdentifierOptions::default());
        assert!(
            matches!(&output.blocks[0], Block::Header(_, attr, _) if attr.identifier.is_empty())
        );
        assert!(
            matches!(&output.blocks[1], Block::Header(_, attr, _) if attr.identifier == "authored")
        );
    }
}
