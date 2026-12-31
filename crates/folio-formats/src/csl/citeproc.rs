//! The `--citeproc` pass: citations and bibliography of a document, formatted
//! by a CSL style without any network access.

use super::Abbreviations;
use super::budget::{self, Budget};
use super::evaluate::Cite;
use super::item::{self, Item};
use super::locale::Locales;
use super::locator;
use super::markup::push_inline;
use super::output;
use super::processor::{CitationItem, Processor, RenderedCitation};
use super::style::{self, Parsed, Position, Style};
use super::text_case;
use crate::layout::blocks::is_punctuation;
use folio_core::model::{
    Attr, Block, Caption, Citation, CitationMode, Document, Inline, MetaValue, Row,
};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

/// Pandoc's default style, Chicago Manual of Style author-date.
pub(crate) const DEFAULT_STYLE: &str = include_str!("../../data/csl/chicago-author-date.csl");
const DEFAULT_STYLE_ID: &str = "http://www.zotero.org/styles/chicago-author-date";

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CiteprocReport {
    pub warnings: Vec<String>,
}

/// Why the text of a style cannot be used.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StyleError {
    Invalid(String),
    /// The style only names another one, which is never fetched.
    Dependent(String),
}

impl fmt::Display for StyleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => f.write_str(message),
            Self::Dependent(parent) => write!(
                f,
                "the style only refers to {parent}; use the CSL file of that style"
            ),
        }
    }
}

impl std::error::Error for StyleError {}

/// A style that was read.
pub struct CitationStyle(Style);

impl CitationStyle {
    /// Read the text of a style, or the default style.
    pub fn parse(source: Option<&str>) -> Result<Self, StyleError> {
        parse_style(source.unwrap_or(DEFAULT_STYLE)).map(Self)
    }

    /// The language of the citations: that of the document, or else that of
    /// the style. It is English if there is no locale for it.
    pub fn language(&self, document: &Document) -> Result<String, String> {
        let wanted = document_language(document);
        select_locales(&self.0, wanted.as_deref()).map(|locales| locales.language)
    }
}

/// Format the citations with a style. The bibliography lists a reference if
/// the document cites it, or if its place in `references` is in `listed`.
pub fn process(
    document: &mut Document,
    style: &CitationStyle,
    abbreviations: Abbreviations,
    listed: &HashSet<usize>,
) -> Result<CiteprocReport, String> {
    process_within(document, style, abbreviations, listed, &Budget::default())
}

fn document_language(document: &Document) -> Option<String> {
    text_option(document, "lang").filter(|language| !language.is_empty())
}

fn select_locales(style: &Style, language: Option<&str>) -> Result<Locales, String> {
    let of_style = style.default_locale.as_deref();
    Locales::select(&style.locales, language.or(of_style).unwrap_or("en-US"))
}

/// [`process`] with an allowance for the work and memory of the whole run.
fn process_within(
    document: &mut Document,
    CitationStyle(style): &CitationStyle,
    abbreviations: Abbreviations,
    listed: &HashSet<usize>,
    budget: &Budget,
) -> Result<CiteprocReport, String> {
    let language = document_language(document);
    let mut locales = select_locales(style, language.as_deref())?;
    if language.is_none() {
        locales.sort_language = "en-US".into();
    }
    let mut collected = Collected {
        groups: Vec::new(),
        nocite: Vec::new(),
        budget,
    };
    collected.document(document);
    budget.check()?;
    let mut report = CiteprocReport::default();

    let (items, by_id) = cited_items(document, &collected, listed, &mut report);
    let abbreviations = Rc::new(abbreviations);
    let mut processor = Processor::new(style, &locales, budget, items, abbreviations)?;
    processor.link_citations = flag(document, "link-citations").unwrap_or(false);
    processor.link_bibliography = flag(document, "link-bibliography").unwrap_or(true);

    let words = locales.locator_words();
    let order = |items: &[(Option<usize>, bool, bool)]| processor.citation_order(items);
    // Pandoc also looks at how each reference would be cited after the last
    // citation, one at a time. It counts these notes from one that is earlier
    // by the number of citations in `nocite`.
    let count = collected.groups.len();
    let mut ids = by_id.keys().collect::<Vec<_>>();
    ids.sort_unstable();
    let mut note = collected.groups.last().map_or(0, |group| group.note);
    note -= i64::try_from(collected.nocite.len()).unwrap_or(i64::MAX);
    let later = ids.into_iter().map(|id| {
        note += 1;
        Group {
            citations: vec![Citation {
                id: id.clone(),
                mode: CitationMode::NormalCitation,
                prefix: Vec::new(),
                suffix: Vec::new(),
                note_number: note,
                hash: 0,
            }],
            note,
        }
    });
    collected.groups.extend(later);
    let cited = &collected.groups[..count];
    let groups = positioned(cited, false, &by_id, &words, style.is_note, order);
    let compared = positioned(
        &collected.groups,
        true,
        &by_id,
        &words,
        style.is_note,
        order,
    );
    for (group, items) in collected.groups.iter().zip(&groups) {
        for entry in items
            .iter()
            .filter_map(|item| item.entry.filter(|_| style.is_note))
        {
            processor.first_notes[entry].get_or_insert(group.note);
        }
    }
    // Citations that leave out the author do not count.
    let shows_author = |item: &&CitationItem| item.mode != CitationMode::SuppressAuthor;
    // Year suffixes follow the order in which citations show their items.
    let shown = compared.iter().flat_map(|group| {
        let places = group.iter().map(|item| {
            let ends = !item.suffix.is_empty();
            (item.entry, ends || !item.prefix.is_empty(), ends)
        });
        let order = processor.citation_order(&places.collect::<Vec<_>>());
        order.into_iter().map(|index| &group[index])
    });
    let cited = shown.filter(shows_author);
    let cited = cited.filter_map(|item| {
        let position = match item.cite.position {
            // All citations look the same then.
            _ if !style.varies_by_position => Position::First,
            Position::Subsequent if item.cite.near_note => Position::NearNote,
            position => position,
        };
        Some((item.entry?, position))
    });
    let cited = cited.collect::<Vec<_>>();
    processor.disambiguate(&cited)?;
    let mut rendered = Vec::with_capacity(groups.len());
    for group in &groups {
        rendered.push(processor.citation(group)?);
    }
    let mut placer = Placer {
        is_note: style.is_note,
        notes_after_punctuation: flag(document, "notes-after-punctuation").unwrap_or(style.is_note),
        rendered: rendered.into_iter(),
        locales: &locales,
    };
    placer.document(document);

    if flag(document, "suppress-bibliography") != Some(true) {
        let entries = processor.bibliography()?;
        if style.bibliography.is_some() {
            place_bibliography(document, style, entries, budget);
            budget.check()?;
        }
    }
    let mut seen = HashSet::new();
    report.warnings.extend(processor.warnings);
    report
        .warnings
        .retain(|warning| seen.insert(warning.clone()));
    report
        .warnings
        .extend(processor.undefined_macros.into_warnings());
    Ok(report)
}

fn parse_style(source: &str) -> Result<Style, StyleError> {
    match style::parse(source).map_err(StyleError::Invalid)? {
        Parsed::Independent(style) => Ok(*style),
        Parsed::Dependent(parent) if parent == DEFAULT_STYLE_ID && source != DEFAULT_STYLE => {
            parse_style(DEFAULT_STYLE)
        }
        Parsed::Dependent(parent) => Err(StyleError::Dependent(parent)),
    }
}

fn text_option(document: &Document, name: &str) -> Option<String> {
    match document.metadata.get(name)? {
        MetaValue::String(text) => Some(text.clone()),
        MetaValue::Inlines(inlines) => Some(crate::layout::blocks::stringify(inlines)),
        _ => None,
    }
}

fn flag(document: &Document, name: &str) -> Option<bool> {
    match document.metadata.get(name)? {
        MetaValue::Bool(value) => Some(*value),
        MetaValue::String(text) => Some(text == "true"),
        MetaValue::Inlines(inlines) => Some(crate::layout::blocks::stringify(inlines) == "true"),
        _ => None,
    }
}

/// The references that the document cites, in the order of their citation, and
/// after them the others that the bibliography shows, in the order they are
/// listed. The last one with an id counts, among those that are wanted.
fn cited_items(
    document: &Document,
    collected: &Collected,
    listed: &HashSet<usize>,
    report: &mut CiteprocReport,
) -> (Vec<(usize, Item)>, HashMap<String, usize>) {
    let cited = collected.groups.iter().flat_map(|group| &group.citations);
    let cited = cited.map(|citation| &citation.id).collect::<Vec<_>>();
    let named = cited.iter().copied().chain(&collected.nocite);
    let named = named.map(String::as_str).collect::<HashSet<_>>();
    let everything = collected.nocite.iter().any(|id| id == "*");
    let mut available: HashMap<String, (usize, Item)> = HashMap::new();
    for (place, item) in item::placed_items(document) {
        if everything || listed.contains(&place) || named.contains(item.id.as_str()) {
            available.insert(item.id.clone(), (place, item));
        }
    }
    let mut others = available
        .iter()
        .map(|(id, (place, _))| (*place, id.clone()))
        .collect::<Vec<_>>();
    others.sort_unstable();
    let mut wanted = cited
        .into_iter()
        .map(|id| (id.clone(), true))
        .collect::<Vec<_>>();
    wanted.extend(others.into_iter().map(|(_, id)| (id, false)));
    let mut items = Vec::new();
    let mut by_id = HashMap::new();
    for (id, warn) in wanted {
        if by_id.contains_key(&id) {
            continue;
        }
        match available.remove(&id) {
            Some(item) => {
                by_id.insert(id, items.len());
                items.push(item);
            }
            None if warn => {
                let warning = format!("citation {id} not found");
                if !report.warnings.contains(&warning) {
                    report.warnings.push(warning);
                }
            }
            None => {}
        }
    }
    report.warnings.sort();
    (items, by_id)
}

/// One `Cite` element of the document.
struct Group {
    citations: Vec<Citation>,
    note: i64,
}

/// Whether inlines are inside a footnote, and whether they start it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Place {
    Text,
    Note,
    NoteStart,
}

impl Place {
    /// The place of inlines inside others.
    fn inside(self) -> Self {
        if self == Self::Text {
            Self::Text
        } else {
            Self::Note
        }
    }
}

/// Something done to every citation in document order.
trait Visitor {
    /// Handle one citation. `last` is set when nothing follows it.
    fn cite(
        &mut self,
        citations: &mut Vec<Citation>,
        content: &mut Vec<Inline>,
        place: Place,
        last: bool,
    );

    fn list(&mut self, _inlines: &mut Vec<Inline>) {}

    fn division(&mut self, _attr: &mut Attr, _children: &mut Vec<Block>) {}

    fn meta(&mut self, value: &mut MetaValue) {
        match value {
            MetaValue::Map(fields) => fields.values_mut().for_each(|value| self.meta(value)),
            MetaValue::List(values) => values.iter_mut().for_each(|value| self.meta(value)),
            MetaValue::Inlines(inlines) => self.inlines(inlines, Place::Text),
            MetaValue::Blocks(blocks) => self.blocks(blocks, Place::Text),
            MetaValue::Bool(_) | MetaValue::String(_) => {}
        }
    }

    fn inlines(&mut self, inlines: &mut Vec<Inline>, place: Place) {
        let count = inlines.len();
        for (index, inline) in inlines.iter_mut().enumerate() {
            match inline {
                Inline::Cite(citations, content) => {
                    let place = match place {
                        Place::NoteStart if index > 0 => Place::Note,
                        place => place,
                    };
                    self.cite(citations, content, place, index + 1 == count);
                }
                Inline::Emph(children)
                | Inline::Underline(children)
                | Inline::Strong(children)
                | Inline::Strikeout(children)
                | Inline::Superscript(children)
                | Inline::Subscript(children)
                | Inline::SmallCaps(children)
                | Inline::Quoted(_, children)
                | Inline::Link(_, children, _)
                | Inline::Image(_, children, _)
                | Inline::Span(_, children) => {
                    self.inlines(children, place.inside());
                }
                Inline::Note(blocks) => {
                    if let Some((Block::Para(first) | Block::Plain(first), rest)) =
                        blocks.split_first_mut()
                    {
                        self.inlines(first, Place::NoteStart);
                        self.blocks(rest, Place::Note);
                    } else {
                        self.blocks(blocks, Place::Note);
                    }
                }
                Inline::Str(_)
                | Inline::Code(..)
                | Inline::Space
                | Inline::SoftBreak
                | Inline::LineBreak
                | Inline::Math(..)
                | Inline::RawInline(..) => {}
            }
        }
        self.list(inlines);
    }

    fn caption(&mut self, caption: &mut Caption, place: Place) {
        if let Some(short) = &mut caption.short {
            self.inlines(short, place);
        }
        self.blocks(&mut caption.long, place);
    }

    fn rows(&mut self, rows: &mut [Row], place: Place) {
        for cell in rows.iter_mut().flat_map(|row| &mut row.cells) {
            self.blocks(&mut cell.blocks, place);
        }
    }

    fn blocks(&mut self, blocks: &mut [Block], place: Place) {
        for block in blocks {
            match block {
                Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                    self.inlines(inlines, place);
                }
                Block::LineBlock(lines) => {
                    for line in lines {
                        self.inlines(line, place);
                    }
                }
                Block::BlockQuote(children) => self.blocks(children, place),
                Block::Div(attr, children) => {
                    self.blocks(children, place);
                    self.division(attr, children);
                }
                Block::Figure(_, caption, children) => {
                    self.caption(caption, place);
                    self.blocks(children, place);
                }
                Block::OrderedList(_, items) | Block::BulletList(items) => {
                    for item in items {
                        self.blocks(item, place);
                    }
                }
                Block::DefinitionList(items) => {
                    for (term, definitions) in items {
                        self.inlines(term, place);
                        for definition in definitions {
                            self.blocks(definition, place);
                        }
                    }
                }
                Block::Table(table) => {
                    self.caption(&mut table.caption, place);
                    self.rows(&mut table.head.rows, place);
                    for body in &mut table.bodies {
                        self.rows(&mut body.intermediate_head, place);
                        self.rows(&mut body.body_rows, place);
                    }
                    self.rows(&mut table.foot.rows, place);
                }
                Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
            }
        }
    }
}

/// The citations of a document. The reader numbered the notes that they are
/// or would be in.
struct Collected<'a> {
    groups: Vec<Group>,
    nocite: Vec<String>,
    budget: &'a Budget,
}

impl Collected<'_> {
    fn document(&mut self, document: &mut Document) {
        for (key, value) in &mut document.metadata {
            let cited = self.groups.len();
            self.meta(value);
            if key == "nocite" {
                let citations = self.groups.drain(cited..).flat_map(|group| group.citations);
                self.nocite.extend(citations.map(|citation| citation.id));
                let mut ids = Vec::new();
                written_ids(value, &mut ids);
                self.nocite.extend(ids);
            }
        }
        self.blocks(&mut document.blocks, Place::Text);
    }
}

impl Visitor for Collected<'_> {
    fn cite(
        &mut self,
        citations: &mut Vec<Citation>,
        _content: &mut Vec<Inline>,
        place: Place,
        _last: bool,
    ) {
        let index = self.groups.len();
        self.groups.push(Group {
            citations: Vec::new(),
            note: 0,
        });
        for citation in citations.iter_mut() {
            self.inlines(&mut citation.prefix, place);
            self.inlines(&mut citation.suffix, place);
        }
        // Citations inside others are copied with each of them.
        let affixes = |citation: &Citation| {
            budget::weight(&citation.prefix) + budget::weight(&citation.suffix)
        };
        if !self.budget.hold(citations.iter().map(affixes).sum()) {
            return;
        }
        self.groups[index] = Group {
            citations: citations.clone(),
            note: citations.first().map_or(0, |first| first.note_number),
        };
    }
}

/// Keys that `nocite` gives as text, such as `@key`.
fn written_ids(value: &MetaValue, ids: &mut Vec<String>) {
    let text = match value {
        MetaValue::String(text) => text.clone(),
        MetaValue::Inlines(inlines) => inlines
            .iter()
            .map(|inline| match inline {
                Inline::Str(text) => text.as_str(),
                _ => " ",
            })
            .collect(),
        MetaValue::List(values) => {
            for value in values {
                written_ids(value, ids);
            }
            return;
        }
        _ => return,
    };
    for word in text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '[' | ']')) {
        if let Some(id) = word.strip_prefix('@').filter(|id| !id.is_empty()) {
            ids.push(id.trim_matches(['{', '}']).to_owned());
        }
    }
}

/// Notes this far apart are no longer near. The reference does not follow the
/// `near-note-distance` of a style.
const NEAR_NOTES: i64 = 5;

/// Resolve every citation to its reference, locator and position. Positions
/// follow the order that the style sorts the items of a citation in. Locators
/// do not count where citations are only compared.
fn positioned(
    groups: &[Group],
    ignores_locators: bool,
    by_id: &HashMap<String, usize>,
    words: &[(String, &'static str)],
    is_note: bool,
    order: impl Fn(&[(Option<usize>, bool, bool)]) -> Vec<usize>,
) -> Vec<Vec<CitationItem>> {
    let mut last_note: HashMap<String, (i64, i64)> = HashMap::new();
    let mut previous: Option<(String, Option<locator::Locator>)> = None;
    // What the note at hand cites first, and whether it cites anything else.
    let mut work: Option<&String> = None;
    let mut cites_several = false;
    let mut positioned = Vec::with_capacity(groups.len());
    for (index, group) in groups.iter().enumerate() {
        // "Ibid." cannot refer to a note that cites several works so far.
        if cites_several {
            previous = None;
        }
        if index == 0 || groups[index - 1].note != group.note {
            work = group.citations.first().map(|citation| &citation.id);
            cites_several = false;
        }
        cites_several |= group
            .citations
            .iter()
            .any(|citation| Some(&citation.id) != work);
        let split = group
            .citations
            .iter()
            .map(|citation| locator::split(&citation.suffix, words))
            .collect::<Vec<_>>();
        let places = group.citations.iter().zip(&split);
        let places = places.map(|(citation, (_, suffix))| {
            let ends = !suffix.is_empty();
            let affixed = ends || !citation.prefix.is_empty();
            (by_id.get(&citation.id).copied(), affixed, ends)
        });
        let order = order(&places.collect::<Vec<_>>());
        let mut items: Vec<(usize, CitationItem)> = Vec::with_capacity(group.citations.len());
        for place in order {
            let citation = &group.citations[place];
            let (found, suffix) = split[place].clone();
            let position = match (&previous, last_note.contains_key(&citation.id)) {
                (_, false) => Position::First,
                (Some((id, _)), true) if *id == citation.id && ignores_locators => Position::Ibid,
                (Some((id, before)), true) if *id == citation.id => match (before, &found) {
                    (None, None) => Position::Ibid,
                    (None, Some(_)) => Position::IbidWithLocator,
                    (Some(_), None) => Position::Subsequent,
                    (Some(before), Some(found)) if before == found => Position::Ibid,
                    (Some(_), Some(_)) => Position::IbidWithLocator,
                },
                _ => Position::Subsequent,
            };
            // In-text styles have no notes to count or refer to.
            let known = last_note.get(&citation.id).copied();
            let known_note = known.filter(|_| is_note);
            let cite = Cite {
                locator: found.clone(),
                position,
                near_note: known_note.is_some_and(|(_, last)| group.note - last < NEAR_NOTES),
                first_note: is_note.then(|| known.map_or(group.note, |(first, _)| first)),
            };
            let first = known.map_or(group.note, |(first, _)| first);
            last_note.insert(citation.id.clone(), (first, group.note));
            previous = Some((citation.id.clone(), found));
            let item = CitationItem {
                id: citation.id.clone(),
                entry: by_id.get(&citation.id).copied(),
                mode: citation.mode,
                prefix: citation.prefix.clone(),
                suffix,
                cite,
            };
            items.push((place, item));
        }
        if items.len() > 1 {
            previous = None;
        }
        items.sort_by_key(|(index, _)| *index);
        positioned.push(items.into_iter().map(|(_, item)| item).collect());
    }
    positioned
}

/// Puts the rendered citations into the document.
struct Placer<'a> {
    locales: &'a Locales,
    is_note: bool,
    notes_after_punctuation: bool,
    rendered: std::vec::IntoIter<RenderedCitation>,
}

impl Placer<'_> {
    fn document(&mut self, document: &mut Document) {
        for (key, value) in &mut document.metadata {
            match key.as_str() {
                "nocite" => {}
                // Citations inside references count, but only their copies in
                // the bibliography would show.
                "references" => self.meta(&mut value.clone()),
                _ => self.meta(value),
            }
        }
        self.blocks(&mut document.blocks, Place::Text);
    }

    fn in_note(rendered: RenderedCitation, author_in_text: bool, last: bool) -> Vec<Inline> {
        let RenderedCitation {
            author,
            mut body,
            only_author,
            ..
        } = rendered;
        output::drop_leading_marks(&mut body);
        if !author_in_text {
            drop_final_period(&mut body);
            let mut content = vec![Inline::Str("(".into())];
            content.extend(body);
            content.push(Inline::Str(")".into()));
            return content;
        }
        if !last {
            drop_final_period(&mut body);
        }
        let mut content = author;
        if body.is_empty() {
            if !only_author {
                content.push(Inline::Span(Attr::empty(), Vec::new()));
            }
            return content;
        }
        if !content.is_empty() {
            content.push(Inline::Str(",".into()));
            content.push(Inline::Space);
        }
        content.extend(body);
        content
    }
}

impl Visitor for Placer<'_> {
    fn cite(
        &mut self,
        citations: &mut Vec<Citation>,
        content: &mut Vec<Inline>,
        place: Place,
        last: bool,
    ) {
        // Pandoc shows a citation inside the affix of another in its place.
        // The text of the outer one goes to the first inside it, and so on.
        for citation in citations.iter_mut() {
            self.inlines(&mut citation.prefix, place);
            self.inlines(&mut citation.suffix, place);
        }
        let Some(mut rendered) = self.rendered.next() else {
            return;
        };
        if self.is_note {
            drop_spaces_before_notes(&mut rendered.body);
        }
        let mode = citations.first().map(|citation| citation.mode);
        let author_in_text = mode == Some(CitationMode::AuthorInText);
        *content = match place {
            _ if !self.is_note => joined(rendered),
            Place::NoteStart => {
                let RenderedCitation {
                    mut author,
                    mut body,
                    only_author,
                    ..
                } = rendered;
                if author.is_empty() && !(body.is_empty() && author_in_text) {
                    output::drop_leading_marks(&mut body);
                    if author_in_text && !last {
                        drop_final_period(&mut body);
                    }
                    author = body;
                } else {
                    author = Self::in_note(
                        RenderedCitation {
                            author,
                            body,
                            only_author,
                            has_author: true,
                        },
                        true,
                        last,
                    );
                }
                if author_in_text {
                    author
                } else {
                    vec![Inline::Span(Attr::empty(), author)]
                }
            }
            Place::Note => Self::in_note(rendered, author_in_text, last),
            Place::Text => {
                let RenderedCitation {
                    author,
                    mut body,
                    only_author,
                    ..
                } = rendered;
                let mut content = author;
                if !only_author {
                    output::drop_leading_marks(&mut body);
                    let links = body.len() - output::past_empty_links(&body).len();
                    text_case::capitalize_first(&mut body[links..]);
                    content.push(Inline::Note(vec![Block::Para(body)]));
                }
                content
            }
        };
    }

    fn list(&mut self, inlines: &mut Vec<Inline>) {
        attach_notes(inlines, self.notes_after_punctuation, self.locales);
    }
}

/// A footnote at the end of a citation, or before punctuation in it, follows
/// the text without a space.
fn drop_spaces_before_notes(inlines: &mut Vec<Inline>) {
    let mut kept = 0;
    for index in 0..inlines.len() {
        let space_before_note =
            is_space(&inlines[index]) && matches!(inlines.get(index + 1), Some(Inline::Note(_)));
        let ends = space_before_note
            && match inlines.get(index + 2) {
                Some(Inline::Str(text)) => text.starts_with(is_punctuation),
                next => next.is_none(),
            };
        if !ends {
            inlines.swap(kept, index);
            kept += 1;
        }
    }
    inlines.truncate(kept);
}

/// The author, if apart, and the rest of a citation in running text.
fn joined(rendered: RenderedCitation) -> Vec<Inline> {
    let mut content = rendered.author;
    if !rendered.has_author {
        return rendered.body;
    }
    let separated = matches!(
        output::first_character(output::past_empty_links(&rendered.body)),
        None | Some(',' | '.' | ' ')
    );
    if !separated {
        push_inline(&mut content, Inline::Space);
    }
    let mut body = rendered.body.into_iter();
    if let Some(first) = body.next() {
        push_inline(&mut content, first);
    }
    content.extend(body);
    output::remove_last_spaces(&mut content);
    content
}

fn drop_final_period(inlines: &mut [Inline]) {
    match inlines.last_mut() {
        Some(Inline::Str(text)) => {
            if text.ends_with('.') {
                text.pop();
            }
        }
        Some(
            Inline::Emph(children)
            | Inline::Strong(children)
            | Inline::Underline(children)
            | Inline::SmallCaps(children)
            | Inline::Link(_, children, _),
        ) => drop_final_period(children),
        // The last string of a quotation is its closing mark.
        Some(Inline::Span(_, children)) => {
            if let Some((_, quoted)) = children.split_last_mut() {
                drop_final_period(quoted);
            }
        }
        _ => {}
    }
}

/// Whether a citation starts with a footnote or is raised like one.
fn is_mark(inline: &Inline) -> bool {
    matches!(
        inline,
        Inline::Cite(_, content)
            if matches!(content.as_slice(), [Inline::Note(_), ..] | [Inline::Superscript(_)])
    )
}

fn has_note(inline: &Inline) -> bool {
    matches!(
        inline,
        Inline::Cite(_, content)
            if content.iter().any(|inline| matches!(inline, Inline::Note(_)))
    )
}

fn is_space(inline: &Inline) -> bool {
    matches!(inline, Inline::Space | Inline::SoftBreak)
}

/// Footnote marks follow the word before them without a space and, where the
/// document wants it, the punctuation after them.
fn attach_notes(inlines: &mut Vec<Inline>, after_punctuation: bool, locales: &Locales) {
    let in_quotes = locales.punctuation_in_quote();
    let [_, close, ..] = locales.quotes();
    let mut index = 0;
    while index < inlines.len() {
        if index + 2 < inlines.len() + 1
            && inlines.get(index + 1).is_some_and(is_space)
            && inlines.get(index + 2).is_some_and(is_mark)
        {
            inlines.remove(index + 1);
            if after_punctuation
                && let Some(marks) = leading_marks(inlines.get_mut(index + 2), is_movable)
            {
                drop_empty(inlines, index + 2);
                match output::closing_quotation(&mut inlines[index], &[close]) {
                    Some((quoted, end)) if in_quotes && marks.starts_with(['.', ',']) => {
                        if !ends_with_punctuation(&quoted[..end]) {
                            quoted.insert(end, Inline::Str(marks));
                        }
                    }
                    _ => {
                        inlines.insert(index + 1, Inline::Str(marks));
                        index += 1;
                    }
                }
            }
            index += 2;
            continue;
        }
        let ends_in_period = |content: &[Inline]| {
            // A footnote follows the author, whose period counts.
            let text = match content {
                [author @ .., Inline::Note(_)] => author,
                all => all,
            };
            // A closing quotation mark hides a period before it.
            crate::layout::blocks::stringify(text).ends_with('.')
        };
        if let Inline::Cite(_, content) = &inlines[index]
            && ends_in_period(content)
            && let Some(Inline::Str(text)) = inlines.get_mut(index + 1)
            && text == "."
        {
            inlines.remove(index + 1);
        }
        if after_punctuation && has_note(&inlines[index]) {
            let stops = ['.', ',', ';', ':', '?', '!'];
            let next = inlines.get_mut(index + 1);
            let next =
                next.filter(|next| matches!(next, Inline::Str(text) if text.starts_with(stops)));
            if let Some(marks) = leading_marks(next, is_punctuation) {
                drop_empty(inlines, index + 1);
                if let Inline::Cite(_, content) = &mut inlines[index] {
                    let at = content
                        .iter()
                        .position(|inline| matches!(inline, Inline::Note(_)))
                        .unwrap_or(0);
                    // One bracket or quotation mark hides no punctuation.
                    let closing = [')', ']', '}', '”', '’', '“', '»', '"', '\''];
                    let before = crate::layout::blocks::stringify(&content[..at]);
                    if !before
                        .strip_suffix(closing)
                        .unwrap_or(&before)
                        .ends_with(stops)
                    {
                        // The mark goes into a quotation, but after its end.
                        match at.checked_sub(1).map(|last| &mut content[last]) {
                            Some(Inline::Span(_, quotation))
                                if in_quotes
                                    && marks.starts_with(['.', ','])
                                    && matches!(quotation.last(), Some(Inline::Str(mark)) if mark == close) =>
                            {
                                let rest = marks[1..].to_owned();
                                quotation.push(Inline::Str(marks[..1].to_owned()));
                                if !rest.is_empty() {
                                    content.insert(at, Inline::Str(rest));
                                }
                            }
                            _ => content.insert(at, Inline::Str(marks)),
                        }
                    }
                }
            }
        }
        index += 1;
    }
}

fn is_movable(character: char) -> bool {
    is_punctuation(character) && !matches!(character, '–' | '—')
}

/// Take the leading characters that match out of a string.
fn leading_marks(inline: Option<&mut Inline>, matches: impl Fn(char) -> bool) -> Option<String> {
    let Some(Inline::Str(text)) = inline else {
        return None;
    };
    let end = text.find(|c: char| !matches(c)).unwrap_or(text.len());
    if end == 0 {
        return None;
    }
    let rest = text.split_off(end);
    Some(std::mem::replace(text, rest))
}

fn drop_empty(inlines: &mut Vec<Inline>, index: usize) {
    if matches!(&inlines[index], Inline::Str(text) if text.is_empty()) {
        inlines.remove(index);
    }
}

fn ends_with_punctuation(inlines: &[Inline]) -> bool {
    output::last_character(inlines)
        .is_some_and(|character| matches!(character, '.' | ',' | '?' | '!' | ';' | ':'))
}

/// Puts the bibliography into every division that the document sets aside for
/// it.
struct Filler<'a> {
    classes: Vec<String>,
    key_values: Vec<(String, String)>,
    entries: Vec<Block>,
    /// Budget units for a copy of the entries.
    weight: u64,
    budget: &'a Budget,
    filled: bool,
}

impl Visitor for Filler<'_> {
    fn cite(&mut self, _: &mut Vec<Citation>, _: &mut Vec<Inline>, _: Place, _: bool) {}

    fn division(&mut self, attr: &mut Attr, children: &mut Vec<Block>) {
        // The input files of `--file-scope` have prefixes on identifiers.
        if attr.identifier != "refs" && !attr.identifier.ends_with("__refs") {
            return;
        }
        self.filled = true;
        if !self.budget.hold(self.weight) {
            return;
        }
        for class in &self.classes {
            if !attr.classes.contains(class) {
                attr.classes.push(class.clone());
            }
        }
        attr.key_values.extend(self.key_values.iter().cloned());
        children.extend(self.entries.iter().cloned());
    }
}

fn place_bibliography(
    document: &mut Document,
    style: &Style,
    entries: Vec<super::processor::RenderedEntry>,
    budget: &Budget,
) {
    let options = &style.bibliography_options;
    let mut classes = vec!["references".to_owned(), "csl-bib-body".to_owned()];
    if options.hanging_indent {
        classes.push("hanging-indent".into());
    }
    let mut key_values = Vec::new();
    for (name, spacing) in [
        ("entry-spacing", options.entry_spacing),
        (
            "line-spacing",
            options.line_spacing.filter(|spacing| *spacing > 1),
        ),
    ] {
        if let Some(spacing) = spacing {
            key_values.push((name.to_owned(), spacing.to_string()));
        }
    }
    let weights = entries.iter().map(|entry| budget::weight(&entry.inlines));
    let weight = weights.sum::<u64>() + (entries.len() * size_of::<Block>() * 2) as u64;
    let content = entries
        .into_iter()
        .map(|entry| {
            Block::Div(
                Attr {
                    identifier: format!("ref-{}", entry.id),
                    classes: vec!["csl-entry".into()],
                    key_values: Vec::new(),
                },
                vec![Block::Para(entry.inlines)],
            )
        })
        .collect::<Vec<_>>();
    let title = match document.metadata.get("reference-section-title") {
        Some(MetaValue::Inlines(inlines)) => inlines.clone(),
        Some(MetaValue::String(text)) => super::text_inlines(text),
        Some(MetaValue::Blocks(blocks)) => match blocks.as_slice() {
            [Block::Plain(inlines) | Block::Para(inlines)] => inlines.clone(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let heading = (!title.is_empty()).then(|| {
        Block::Header(
            1,
            Attr {
                identifier: "bibliography".into(),
                classes: vec!["unnumbered".into()],
                key_values: Vec::new(),
            },
            title,
        )
    });
    if content.is_empty() {
        return;
    }
    let mut filler = Filler {
        classes,
        key_values,
        entries: content,
        weight,
        budget,
        filled: false,
    };
    filler.blocks(&mut document.blocks, Place::Text);
    let Filler {
        classes,
        key_values,
        entries: content,
        filled,
        ..
    } = filler;
    if filled {
        return;
    }
    match heading {
        Some(heading) => document.blocks.push(heading),
        None => {
            if let Some(Block::Header(_, attr, _)) = document.blocks.last_mut()
                && !attr.classes.iter().any(|class| class == "unnumbered")
            {
                attr.classes.push("unnumbered".into());
            }
        }
    }
    document.blocks.push(Block::Div(
        Attr {
            identifier: "refs".into(),
            classes,
            key_values,
        },
        content,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A document that cites papers from one year, each on its own. The given
    /// names depend on the paper and on the place in its list of authors.
    fn papers(count: usize, authors: usize, given: impl Fn(usize, usize) -> String) -> Document {
        let text = |text: String| MetaValue::String(text);
        let mut document = Document::empty();
        let mut references = Vec::new();
        for paper in 0..count {
            let author = |place: usize| {
                MetaValue::Map(BTreeMap::from([
                    ("family".into(), text(format!("Fam{place}"))),
                    ("given".into(), text(given(paper, place))),
                ]))
            };
            references.push(MetaValue::Map(BTreeMap::from([
                ("id".into(), text(format!("p{paper}"))),
                ("type".into(), text("book".into())),
                ("title".into(), text(format!("Title {paper:02}"))),
                ("issued".into(), text("2012".into())),
                (
                    "author".into(),
                    MetaValue::List((0..authors).map(author).collect()),
                ),
            ])));
            let citation = Citation {
                id: format!("p{paper}"),
                mode: CitationMode::NormalCitation,
                prefix: Vec::new(),
                suffix: Vec::new(),
                note_number: 0,
                hash: 0,
            };
            let cite = Inline::Cite(vec![citation], Vec::new());
            document.blocks.push(Block::Para(vec![cite]));
        }
        let references = MetaValue::List(references);
        document.metadata.insert("references".into(), references);
        document
    }

    fn run(document: &mut Document, style: Option<&str>, budget: &Budget) -> Result<(), String> {
        let style = CitationStyle::parse(style).map_err(|error| error.to_string())?;
        let listed = HashSet::new();
        process_within(document, &style, Abbreviations::default(), &listed, budget).map(|_| ())
    }

    fn citation(document: &Document, index: usize) -> String {
        match &document.blocks[index] {
            Block::Para(inlines) => match &inlines[0] {
                Inline::Cite(_, content) => crate::layout::blocks::stringify(content),
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }

    /// A style whose citations call a macro with this content many times.
    fn repeating(depth: usize, content: &str) -> String {
        let mut macros = String::new();
        for level in 0..depth {
            let call = format!(r#"<text macro="m{}"/>"#, level + 1);
            macros += &format!(r#"<macro name="m{level}">{call}{call}</macro>"#);
        }
        format!(
            r#"<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0">{macros}<macro name="m{depth}">{content}</macro><citation><layout><text macro="m0"/></layout></citation></style>"#
        )
    }

    #[test]
    fn citation_titles_keep_literal_noncharacters() {
        let mut document = papers(1, 1, |_, _| "A.".into());
        let Some(MetaValue::List(references)) = document.metadata.get_mut("references") else {
            panic!("missing references");
        };
        let MetaValue::Map(reference) = &mut references[0] else {
            panic!("missing reference fields");
        };
        let title = "Coast\u{fdd0}line";
        reference.insert("title".into(), MetaValue::String(title.into()));
        let style = r#"<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0"><citation><layout><text variable="title"/></layout></citation></style>"#;
        run(&mut document, Some(style), &Budget::default()).unwrap();
        assert_eq!(citation(&document, 0), title);
    }

    #[test]
    fn long_lists_with_the_same_authors_take_little_work() {
        for count in [3, 10, 40] {
            let budget = Budget::default();
            let mut document = papers(count, 100, |_, _| "A. B.".into());
            run(&mut document, None, &budget).unwrap();
            assert_eq!(citation(&document, 0), "(Fam0 et al. 2012a)");
            assert_eq!(citation(&document, 2), "(Fam0 et al. 2012c)");
            // One rendering for every number of names would take a hundred
            // times as much.
            let work = budget.work() / count as u64;
            assert!(work < 3_000_000, "{work} units for each of {count}");
        }
    }

    #[test]
    fn long_lists_with_different_given_names_take_little_work() {
        // Paper N differs from all others in author N only.
        let given = |paper, place| if paper == place { "B." } else { "A." }.to_owned();
        for (count, most) in [(3, 3_000_000), (10, 5_000_000), (40, 15_000_000)] {
            let budget = Budget::default();
            let mut document = papers(count, 100, given);
            run(&mut document, None, &budget).unwrap();
            assert_eq!(citation(&document, 0), "(B. Fam0 et al. 2012)");
            let work = budget.work() / count as u64;
            assert!(work < most, "{work} units for each of {count}");
        }
        // Only the last author differs.
        let given = |paper: usize, place| match place {
            99 => format!("{}ob", ['B', 'C', 'D'][paper]),
            _ => "A.".to_owned(),
        };
        let budget = Budget::default();
        let mut document = papers(3, 100, given);
        run(&mut document, None, &budget).unwrap();
        assert!(citation(&document, 1).ends_with("Fam98, and C. Fam99 2012)"));
        assert!(budget.work() < 60_000_000, "{}", budget.work());
    }

    #[test]
    fn the_allowance_covers_all_references_together() {
        let style = repeating(8, r#"<text value="a"/>"#);
        let budget = Budget::new(5_000_000, u64::MAX);
        run(&mut papers(1, 1, |_, _| "A.".into()), Some(&style), &budget).unwrap();
        assert!(budget.work() < 5_000_000);
        let budget = Budget::new(5_000_000, u64::MAX);
        let mut document = papers(50, 1, |_, _| "A.".into());
        let error = run(&mut document, Some(&style), &budget).unwrap_err();
        assert!(error.contains("too much work or memory"), "{error}");
        assert!(budget.work() < 5_100_000, "{}", budget.work());
    }

    #[test]
    fn text_is_charged_before_it_is_repeated() {
        let long = "x".repeat(20_000);
        let style = repeating(15, &format!(r#"<text value="{long}"/>"#));
        let budget = Budget::new(u64::MAX, 10_000_000);
        let mut document = papers(1, 1, |_, _| "A.".into());
        let error = run(&mut document, Some(&style), &budget).unwrap_err();
        assert!(error.contains("too much work or memory"), "{error}");
        assert!(budget.held() < 11_000_000, "{}", budget.held());
    }

    #[test]
    fn a_macro_that_calls_itself_is_named_as_the_cause() {
        let style = repeating(1, r#"<text macro="m0"/><text macro="m0"/>"#);
        let budget = Budget::default();
        let mut document = papers(1, 1, |_, _| "A.".into());
        let error = run(&mut document, Some(&style), &budget).unwrap_err();
        assert!(error.contains("refers to itself"), "{error}");
        assert!(budget.work() < 1_000_000, "{}", budget.work());
    }
}
