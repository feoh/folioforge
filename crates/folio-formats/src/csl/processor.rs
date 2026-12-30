//! Rendering of whole citations and of the bibliography.

use super::Abbreviations;
use super::budget::{self, Budget};
use super::disambiguate::Disambiguation;
use super::evaluate::{
    Cite, Compared, Entry, Evaluator, Mode, UndefinedMacros, identifier_url, is_english,
    recase_layout, strip_periods,
};
use super::item::{Date, Item};
use super::locale::{self, Locales};
use super::locator;
use super::markup::push_inline;
use super::output::{self, Node, Tag, append, append_pieces, link, span};
use super::render_names::{Identities, Identity};
use super::sort;
use super::style::{Area, Collapse, Display, Format, Position, Style, SubstituteRule};
use folio_core::model::{CitationMode, Inline};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// One item of a citation in the document.
pub(super) struct CitationItem {
    pub(super) id: String,
    /// Index of the reference, or nothing when the document has none.
    pub(super) entry: Option<usize>,
    pub(super) mode: CitationMode,
    pub(super) prefix: Vec<Inline>,
    pub(super) suffix: Vec<Inline>,
    pub(super) cite: Cite,
}

/// A rendered citation. The author of an author-in-text citation is apart
/// from the rest.
pub(super) struct RenderedCitation {
    pub(super) author: Vec<Inline>,
    pub(super) body: Vec<Inline>,
    /// Whether the style has a place for the author of an author-in-text
    /// citation, even if nothing is there.
    pub(super) has_author: bool,
    /// Whether the style shows nothing for an author-in-text citation that
    /// follows another of the same reference. It gets no footnote then.
    pub(super) only_author: bool,
}

pub(super) struct RenderedEntry {
    pub(super) id: String,
    pub(super) inlines: Vec<Inline>,
}

/// What an entry sorts by.
type Keys = Rc<[Option<sort::Key>]>;

pub(super) struct Processor<'a> {
    pub(super) style: &'a Style,
    pub(super) locales: &'a Locales,
    pub(super) budget: &'a Budget,
    pub(super) entries: Vec<Entry>,
    /// Rank of each entry among the sort keys of the bibliography, which year
    /// suffixes follow.
    pub(super) order: Vec<usize>,
    /// Entries in the order that the bibliography lists them.
    listed: Vec<usize>,
    /// The note that cites each entry first, in a note style.
    pub(super) first_notes: Vec<Option<i64>>,
    pub(super) link_citations: bool,
    pub(super) link_bibliography: bool,
    pub(super) warnings: Vec<String>,
    pub(super) undefined_macros: UndefinedMacros,
    /// Sort keys of the entries inside a citation.
    citation_keys: Vec<Keys>,
    /// Whether the style places the year suffix itself, in either area.
    explicit_suffix: bool,
}

/// Who a citation names.
pub(super) struct Named {
    pub(super) people: Vec<Rc<Identity>>,
    /// Where in `people` each list of names starts.
    pub(super) lists: Vec<usize>,
    /// The variable of each list that is shown and everyone in it, shown or
    /// not. References are compared without these.
    shown_lists: Vec<(String, Vec<usize>)>,
    truncated: bool,
    says_ibid: bool,
    warnings: Vec<String>,
}

/// What else keeps the same names apart.
#[derive(Clone, Eq, Hash, PartialEq)]
struct Look {
    truncated: bool,
    /// The language that the reference gives, which "et al." is in.
    language: Option<String>,
    /// The variable that the names are from.
    variable: String,
}

/// What the items of a group have in common.
#[derive(Clone, Eq, Hash, PartialEq)]
enum GroupKey {
    /// The variable that is named first and all people in it, shown or not.
    People(String, Vec<usize>),
    /// Several lists that substitute one, with all people in them, and what
    /// is shown of them.
    Lists(Vec<(String, Vec<usize>)>, String),
    /// The names that are shown and who they belong to.
    Shown(String, Vec<usize>, Look),
    /// Text that stands in for names, before any change of case, and the dates
    /// in it.
    Substitute(String, Vec<Vec<Vec<i64>>>),
    /// The text in front of the first date, where nothing stands in for names.
    Text(String),
}

/// A citation item on its way into the citation.
struct Piece<'i> {
    item: &'i CitationItem,
    node: Node,
    /// Whether evaluation produced a names element before citation mode changes it.
    has_names: bool,
    /// Any of these groups the item with others. Items with neither names nor
    /// a year stay apart.
    groups: Vec<GroupKey>,
    /// The years of the dates, for collapsing suffixes. Months and days do not
    /// count.
    years: Vec<Vec<Option<i64>>>,
    /// The citation number, if the citation shows it.
    number: Option<usize>,
    /// Whether the style shows nothing at all for the item. A names element
    /// counts even where it has no output.
    unprinted: bool,
}

/// Items of a citation with the delimiters between them.
#[derive(Default)]
struct Joined {
    inlines: Vec<Inline>,
    /// Whether the last of them collapsed with others of the same names or
    /// ends a range of numbers.
    collapsed: bool,
    /// Whether the last of them shows nothing, so that a delimiter is last.
    is_open: bool,
    /// Whether a delimiter goes before the first of them, whatever follows it.
    takes_delimiter: bool,
    /// Whether the first of them is only a link without content.
    starts_blank: bool,
    /// Whether what follows meets the text before a link without content.
    meets_across: bool,
}

/// What decides where an item of a citation goes.
struct Sorted<'k> {
    keys: &'k Keys,
    affixed: bool,
    /// Whether the item has a suffix, which nothing after it moves across.
    ends: bool,
}

impl Piece<'_> {
    fn shown_years(&self) -> Vec<Vec<Option<i64>>> {
        let mut dates = Vec::new();
        self.node.dates(&mut dates);
        let years = |date: &&Date| {
            let years = date.parts.iter().map(|parts| parts.first().copied());
            years.collect()
        };
        dates.iter().map(years).collect()
    }

    fn is_plain(&self) -> bool {
        self.node.find(Tag::Locator).is_none()
    }

    fn is_affixed(&self) -> bool {
        !(self.item.prefix.is_empty() && self.item.suffix.is_empty())
    }

    fn is_blank(&self) -> bool {
        self.node.is_empty() && !self.is_affixed()
    }

    /// Whether this is only the author of an author-in-text citation.
    fn is_name(&self) -> bool {
        matches!(self.node, Node::Tagged(Tag::Names, _)) && self.number.is_none()
    }
}

impl<'a> Processor<'a> {
    /// Number the cited references and put them in bibliography order.
    pub(super) fn new(
        style: &'a Style,
        locales: &'a Locales,
        budget: &'a Budget,
        items: Vec<(usize, Item)>,
        abbreviations: Rc<Abbreviations>,
    ) -> Result<Self, String> {
        let explicit = |area: &super::style::Area| {
            locale::mentions(&area.children, &style.macros, "year-suffix")
        };
        let mut identities = Identities::default();
        let mut processor = Self {
            style,
            locales,
            budget,
            order: vec![0; items.len()],
            first_notes: vec![None; items.len()],
            listed: (0..items.len()).collect(),
            entries: items
                .into_iter()
                .enumerate()
                .map(|(index, (source, item))| (index, source, item.with_own_variables()))
                .map(|(index, source, item)| Entry {
                    identities: identities.of(&item, style.initialize_with_hyphen),
                    english: is_english(&item).unwrap_or_else(|| locales.is_english()),
                    item,
                    source,
                    number: index + 1,
                    disambiguation: Disambiguation::default(),
                    abbreviations: Rc::clone(&abbreviations),
                })
                .collect(),
            link_citations: false,
            link_bibliography: true,
            warnings: Vec::new(),
            undefined_macros: UndefinedMacros::default(),
            citation_keys: Vec::new(),
            explicit_suffix: explicit(&style.citation)
                || style.bibliography.as_ref().is_some_and(explicit),
        };
        processor.sort_bibliography()?;
        Ok(processor)
    }

    fn sort_bibliography(&mut self) -> Result<(), String> {
        if let Some(area) = &self.style.bibliography
            && !area.sort.is_empty()
        {
            let keys = self.keys(area)?;
            // Among equals, the list follows the source of the references.
            let mut sorted = self.listed.clone();
            sorted.sort_by(|left, right| {
                sort::compare(area, &keys[*left], &keys[*right])
                    .then(self.entries[*left].source.cmp(&self.entries[*right].source))
            });
            for (position, entry) in sorted.iter().enumerate() {
                self.entries[*entry].number = position + 1;
            }
            for pair in sorted.windows(2) {
                let differs = sort::compare(area, &keys[pair[0]], &keys[pair[1]]).is_ne();
                self.order[pair[1]] = self.order[pair[0]] + usize::from(differs);
            }
            self.listed = sorted;
        }
        self.citation_keys = self.keys(&self.style.citation)?;
        Ok(())
    }

    fn keys(&self, area: &Area) -> Result<Vec<Keys>, String> {
        self.entries
            .iter()
            .map(|entry| {
                sort::keys(self.style, self.locales, self.budget, area, entry).map(Rc::from)
            })
            .collect()
    }

    fn evaluate_citation(
        &self,
        entry: usize,
        cite: &Cite,
        comparing: Option<Compared>,
    ) -> Result<(Node, Named), String> {
        let area = &self.style.citation;
        let mut evaluator = Evaluator::new(
            self.style,
            self.locales,
            self.budget,
            &self.entries[entry],
            cite,
            Mode::Citation,
            area,
        );
        evaluator.links = self.link_bibliography;
        evaluator.comparing = comparing;
        evaluator.explicit_year_suffix = self.explicit_suffix;
        evaluator.undefined_macros = comparing.is_none().then_some(&self.undefined_macros);
        let nodes = evaluator.sequence(&area.children);
        self.budget.check()?;
        match evaluator.error {
            Some(error) => Err(error),
            None => Ok((
                Node::Join(String::new(), nodes),
                Named {
                    people: evaluator.people,
                    lists: evaluator.lists,
                    shown_lists: evaluator.shown_lists,
                    truncated: evaluator.truncated,
                    says_ibid: evaluator.says_ibid,
                    warnings: evaluator.warnings,
                },
            )),
        }
    }

    /// The text of a citation without locators and affixes, and who it names.
    /// There is none for "ibid.", which is never ambiguous.
    pub(super) fn plain_citation(
        &self,
        entry: usize,
        position: Position,
        compared: Compared,
    ) -> Result<(String, Named), String> {
        let cite = Cite {
            position: match position {
                Position::NearNote => Position::Subsequent,
                position => position,
            },
            // "Ibid." always follows a note that is near.
            near_note: self.style.is_note
                && !matches!(position, Position::First | Position::Subsequent),
            first_note: self.first_notes[entry],
            ..Cite::default()
        };
        let held = self.budget.held();
        let (node, named) = self.evaluate_citation(entry, &cite, Some(compared))?;
        // Leaving names out counts even where the style does not show it.
        let mark = if named.truncated && compared == Compared::Text {
            "\u{1}"
        } else {
            ""
        };
        let text = if named.says_ibid {
            String::new()
        } else {
            let mut values = String::new();
            node.values(self.budget, &mut values);
            // What shows nothing at all is never ambiguous.
            if values.chars().all(|c| c == '\u{3}') {
                values.clear();
            }
            values + mark
        };
        self.budget.check()?;
        let people = (named.people.len() + named.lists.len()) * 2 * size_of::<usize>();
        self.budget.release(held, (text.len() + people) as u64);
        Ok((text, named))
    }

    pub(super) fn citation(&mut self, items: &[CitationItem]) -> Result<RenderedCitation, String> {
        let held = self.budget.held();
        let rendered = self.rendered_citation(items)?;
        self.budget.check()?;
        let left = budget::weight(&rendered.author) + budget::weight(&rendered.body);
        self.budget.release(held, left);
        Ok(rendered)
    }

    fn rendered_citation(&mut self, items: &[CitationItem]) -> Result<RenderedCitation, String> {
        let budget = self.budget;
        let plain = |node: &Node| node.plain(budget);
        let mut pieces = Vec::with_capacity(items.len());
        let mut keys: Vec<Keys> = Vec::with_capacity(items.len());
        for item in items {
            // Every item takes delimiters and affixes of the layout.
            budget.copy(self.style.citation.text);
            budget.inlines(&item.prefix);
            budget.inlines(&item.suffix);
            budget.check()?;
            let mut groups = Vec::new();
            let (node, number, has_names) = match item.entry {
                Some(entry) => {
                    keys.push(Rc::clone(&self.citation_keys[entry]));
                    let (node, named) = self.evaluate_citation(entry, &item.cite, None)?;
                    let has_names = node.find(Tag::Names).is_some();
                    self.warnings.extend(named.warnings);
                    if let Some(names) = node.find(Tag::Names) {
                        let (unit, lists) = names.first_listed().unwrap_or((names, 0));
                        let count = count_names(unit);
                        let lists = named.shown_lists.get(..lists).unwrap_or_default();
                        if let Some((variable, listed)) = lists.first().filter(|_| count > 0) {
                            let text = plain(unit);
                            if lists.len() > 1 {
                                groups.push(GroupKey::Lists(lists.to_vec(), text));
                            } else {
                                groups.push(GroupKey::People(variable.clone(), listed.clone()));
                                let people = named.people.iter().take(count);
                                let ids = people.map(|person| person.id).collect();
                                let item = &self.entries[entry].item;
                                let look = Look {
                                    truncated: named.truncated,
                                    language: named.truncated.then(|| item.language()).flatten(),
                                    variable: variable.clone(),
                                };
                                groups.push(GroupKey::Shown(text, ids, look));
                            }
                        } else {
                            let compared = Some(Compared::Text);
                            let (raw, _) = self.evaluate_citation(entry, &item.cite, compared)?;
                            let text = raw.find(Tag::Names).map(plain).unwrap_or_default();
                            let mut dates = Vec::new();
                            names.dates(&mut dates);
                            let dates = dates.iter().map(|date| date.parts.clone()).collect();
                            groups.push(GroupKey::Substitute(text, dates));
                        }
                    } else {
                        let mut texts = String::new();
                        if node.before_date(budget, &mut texts) {
                            groups.push(GroupKey::Text(texts));
                        }
                    }
                    let number = node.find(Tag::CitationNumber);
                    let number = number.map(|_| self.entries[entry].number);
                    (node, number, has_names)
                }
                None => {
                    keys.push(vec![None; self.style.citation.sort.len()].into());
                    let text = Inline::Str(format!("{}?", item.id));
                    (Node::Text(vec![Inline::Strong(vec![text])]), None, false)
                }
            };
            pieces.push(Piece {
                item,
                groups,
                years: Vec::new(),
                unprinted: node.is_empty() && !has_names,
                node,
                has_names,
                number,
            });
        }
        let mut author = Vec::new();
        let mut only_author = false;
        let mut has_author = false;
        for (index, piece) in pieces.iter_mut().enumerate() {
            match piece.item.mode {
                CitationMode::NormalCitation => {}
                CitationMode::SuppressAuthor => {
                    piece.node.take_author(budget);
                }
                CitationMode::AuthorInText => {
                    let whole = piece.node.clone();
                    let names = piece.node.take_author(budget);
                    let names = match piece.item.entry {
                        // "Ibid." names nobody, but the text still does.
                        Some(entry)
                            if names.is_none() && piece.item.cite.position != Position::First =>
                        {
                            piece.node = whole.clone();
                            let later = Cite {
                                position: Position::Subsequent,
                                ..piece.item.cite.clone()
                            };
                            let mut later = self.evaluate_citation(entry, &later, None)?.0;
                            let names = later.take_author(budget);
                            only_author = names.is_some() && whole.is_empty();
                            names
                        }
                        _ => names,
                    };
                    has_author |= index == 0 && names.is_some();
                    let names = names.unwrap_or_default();
                    if names.is_empty() {
                        piece.node = whole;
                    } else if index == 0 {
                        author =
                            output::mark_quotations(names.render(budget), self.locales, budget);
                    }
                }
            }
        }
        let sorts = !self.style.citation.sort.is_empty() && pieces.len() > 1;
        if !author.is_empty() && sorts {
            // Sorting may put another reference before the author, so the name
            // takes part as an item of its own.
            let names = Node::Text(author.clone()).tagged(Tag::Names);
            let name = Piece {
                node: names,
                item: pieces[0].item,
                groups: pieces[0].groups.clone(),
                years: Vec::new(),
                has_names: true,
                number: None,
                unprinted: false,
            };
            pieces.insert(0, name);
            keys.insert(0, Rc::clone(&keys[0]));
        }
        let mut chunks = self.sorted_chunks(pieces.into_iter().zip(keys).collect());
        let shows_nothing = |piece: &Piece<'_>| piece.unprinted && !piece.is_affixed();
        for chunk in &mut chunks {
            chunk.retain(|piece| !shows_nothing(piece));
        }
        chunks.retain(|chunk| !chunk.is_empty());
        if !author.is_empty()
            && sorts
            && let Some(first) = chunks.first_mut()
        {
            if first[0].is_name() {
                first.remove(0);
            } else {
                author.clear();
                has_author = false;
            }
        }
        // Collapsing looks at names and dates before their output, so that an
        // item without any stands where a delimiter goes and leads its group.
        let collapses = self.style.citation_options.collapse.is_some();
        for chunk in &mut chunks {
            chunk.retain(|piece| {
                let leads = collapses && (piece.has_names || !piece.node.is_empty());
                leads || self.is_shown(piece)
            });
        }
        chunks.retain(|chunk| !chunk.is_empty());
        let mut lead = Vec::new();
        let options = &self.style.citation_options;
        let layout = &self.style.citation.format.delimiter;
        // The author is an item of its own to collapsed citation numbers.
        if has_author && !self.style.is_note && options.collapse == Some(Collapse::CitationNumber) {
            lead = output::style_text(layout);
        }
        let numbers = options.collapse == Some(Collapse::CitationNumber);
        let mut body = Vec::new();
        let by_year = options.collapse == Some(Collapse::Year);
        let after = options
            .after_collapse_delimiter
            .as_deref()
            .unwrap_or(layout);
        let mut before = Joined::default();
        for (index, chunk) in chunks.into_iter().enumerate() {
            let mut joined = self.join_pieces(chunk, std::mem::take(&mut lead));
            // Collapsed citation numbers count all items, but others only take
            // one delimiter after what is shown.
            let follows = if numbers {
                index > 0
            } else {
                !body.is_empty() && !before.is_open
            };
            if follows && joined.takes_delimiter {
                let delimiter = if by_year || before.collapsed {
                    after
                } else {
                    layout
                };
                append_meeting(
                    &mut body,
                    output::style_text(delimiter),
                    before.meets_across,
                );
                before.meets_across = false;
            }
            joined.is_open |= joined.inlines.is_empty();
            let inlines = std::mem::take(&mut joined.inlines);
            if joined.starts_blank {
                // The text after the link has met its own delimiter.
                body.extend(inlines);
            } else {
                append_meeting(&mut body, inlines, before.meets_across);
            }
            before = joined;
        }
        if body.is_empty() && author.is_empty() {
            // The author in the text is an item of its own.
            let named = items.first();
            let named = named.filter(|item| item.mode == CitationMode::AuthorInText);
            let ids = named.into_iter().chain(items);
            let ids = ids.map(|item| item.id.as_str()).collect::<Vec<_>>();
            self.warnings
                .push(format!("Citation with no printed form: {}", ids.join(",")));
        }
        let format = &self.style.citation.format;
        if body.is_empty() {
            return Ok(RenderedCitation {
                author,
                body,
                has_author,
                only_author,
            });
        }
        // The formatting of the layout covers its affixes.
        let mut whole = output::style_text(&format.prefix);
        output::append_across_links(&mut whole, body);
        output::append_across_links(&mut whole, output::style_text(&format.suffix));
        let mut whole = output::decorated(format, whole);
        if format.strip_periods {
            strip_periods(&mut whole);
        }
        let whole = recase_layout(format, whole);
        Ok(RenderedCitation {
            author,
            body: {
                let mut body = trimmed(whole);
                output::move_punctuation(&mut body, self.locales);
                body
            },
            has_author,
            only_author: false,
        })
    }

    /// The order that the items of a citation are shown in.
    pub(super) fn citation_order(&self, citations: &[(Option<usize>, bool, bool)]) -> Vec<usize> {
        let missing: Keys = vec![None; self.style.citation.sort.len()].into();
        let items = citations.iter().map(|(entry, affixed, ends)| Sorted {
            keys: entry.map_or(&missing, |entry| &self.citation_keys[entry]),
            affixed: *affixed,
            ends: *ends,
        });
        self.chunk_order(&items.collect::<Vec<_>>()).concat()
    }

    /// Divide the items where one has a prefix or suffix, and sort those
    /// without. One with only a prefix leads the items after it.
    fn chunk_order(&self, items: &[Sorted<'_>]) -> Vec<Vec<usize>> {
        let area = &self.style.citation;
        let mut chunks: Vec<Vec<usize>> = Vec::new();
        let mut open = false;
        for (index, item) in items.iter().enumerate() {
            match chunks.last_mut() {
                Some(chunk) if open && !item.affixed => chunk.push(index),
                _ => chunks.push(vec![index]),
            }
            open = !item.ends;
        }
        for chunk in &mut chunks {
            let fixed = usize::from(items[chunk[0]].affixed);
            chunk[fixed..]
                .sort_by(|left, right| sort::compare(area, items[*left].keys, items[*right].keys));
        }
        chunks
    }

    fn sorted_chunks<'i>(&self, pieces: Vec<(Piece<'i>, Keys)>) -> Vec<Vec<Piece<'i>>> {
        let items = pieces.iter().map(|(piece, keys)| Sorted {
            keys,
            affixed: !piece.is_name() && piece.is_affixed(),
            ends: !piece.is_name() && !piece.item.suffix.is_empty(),
        });
        let chunks = self.chunk_order(&items.collect::<Vec<_>>());
        let mut pieces = pieces
            .into_iter()
            .map(|(piece, _)| Some(piece))
            .collect::<Vec<_>>();
        chunks
            .into_iter()
            .map(|chunk| {
                let chunk = chunk.into_iter();
                chunk.filter_map(|index| pieces[index].take()).collect()
            })
            .collect()
    }

    /// Whether a delimiter goes before a text. Unless the style collapses
    /// citations, there is none before punctuation.
    fn takes_delimiter(&self, next: &[Inline]) -> bool {
        self.style.citation_options.collapse.is_some() || !is_separated(next)
    }

    /// Append the items to what stands before them.
    fn join_pieces(&self, pieces: Vec<Piece<'_>>, mut output: Vec<Inline>) -> Joined {
        let options = &self.style.citation_options;
        let layout = &self.style.citation.format.delimiter;
        let collapse = options.collapse.is_some_and(Collapse::is_by_year);
        // Collapsed citation numbers stand alone, not in groups.
        let ranges = options.collapse == Some(Collapse::CitationNumber);
        let by_names = options.cite_group_delimiter.is_some() || collapse;
        if ranges || !by_names {
            let after = options.after_collapse_delimiter.as_ref().unwrap_or(layout);
            let mut index = 0;
            let mut collapsed = false;
            let mut takes_delimiter = true;
            let mut starts_blank = false;
            // What stands before a link without content is the prefix of the
            // item, if anything.
            let mut meets_across = false;
            while index < pieces.len() {
                let end = if ranges {
                    run_end(&pieces, index)
                } else {
                    index
                };
                let next = self.finished(&pieces[index]);
                if index == 0 {
                    takes_delimiter = self.takes_delimiter(&next);
                    starts_blank = is_blank_link(&next);
                } else if self.takes_delimiter(&next) {
                    let delimiter = if collapsed { after } else { layout };
                    append_meeting(&mut output, output::style_text(delimiter), meets_across);
                    meets_across = false;
                }
                collapsed = end > index + 1;
                append_meeting(&mut output, next, meets_across);
                meets_across = !pieces[end].item.prefix.is_empty();
                if collapsed {
                    append_pieces(&mut output, vec![Inline::Str("–".into())]);
                    append_pieces(&mut output, self.finished(&pieces[end]));
                    index = end;
                }
                index += 1;
            }
            return Joined {
                inlines: output,
                collapsed,
                is_open: false,
                takes_delimiter,
                starts_blank,
                meets_across,
            };
        }
        let within = options.cite_group_delimiter.as_deref().unwrap_or(", ");
        let after = options
            .after_collapse_delimiter
            .as_deref()
            .unwrap_or(layout);
        let by_year = options.collapse == Some(Collapse::Year);
        let mut starts_blank = false;
        // What stands before a link without content is the prefix of the item
        // or the rest of its group, if anything.
        let mut meets_across = false;
        let groups = grouped(pieces);
        let mut collapsed = false;
        let mut is_open = false;
        let mut takes_delimiter = None;
        let mut last: Option<Piece<'_>> = None;
        for mut group in groups {
            let between: &str = if by_year || collapsed { after } else { layout };
            let several = group.iter().filter(|piece| !piece.is_name()).count() > 1;
            if collapse {
                for piece in group.iter_mut().skip(1).filter(|piece| !piece.is_name()) {
                    piece.node.take_all_names();
                }
                // The first item stays, and so does what follows a name that
                // is an item of its own.
                let mut leads = true;
                group.retain(|piece| {
                    let blank = if piece.has_names {
                        piece.is_blank()
                    } else {
                        !piece.is_affixed() && piece.node.shows_nothing()
                    };
                    let kept = leads || !blank;
                    leads = piece.is_name();
                    kept
                });
            }
            for piece in &mut group {
                piece.years = piece.shown_years();
            }
            let runs = self.suffix_runs(&group);
            let same_year =
                |pair: &[Piece<'_>]| !pair[0].is_name() && pair[0].years == pair[1].years;
            let suffixes = matches!(
                options.collapse,
                Some(Collapse::YearSuffix | Collapse::YearSuffixRanged)
            );
            let apart = if suffixes {
                // Dates given as text count here, although they do not collapse.
                group.windows(2).any(same_year)
            } else {
                collapse
                    && group.iter().any(|piece| piece.has_names)
                    && group.iter().any(|piece| !piece.is_plain())
            };
            // Without names, items only collapse with others of their year.
            let named = group.iter().any(|piece| piece.has_names);
            collapsed = collapse && several && (named || apart);
            let between_years = if apart { after } else { within };
            let size = group.len();
            for (position, run) in runs.into_iter().enumerate() {
                let next = self.finished(&group[run.start]);
                takes_delimiter.get_or_insert_with(|| self.takes_delimiter(&next));
                // Between groups, the delimiter also follows another one, after
                // a date without text but not after nothing.
                let after_blank =
                    position == 0 && last.as_ref().is_some_and(|last| !last.node.is_empty());
                if !output.is_empty() && (!is_open || after_blank) {
                    let delimiter = match position {
                        0 => between,
                        _ if group[run.start - 1].is_name() => {
                            if by_year {
                                after
                            } else {
                                layout
                            }
                        }
                        // Items of one year that did not collapse stay together.
                        _ if suffixes && same_year(&group[run.start - 1..=run.start]) => {
                            self.suffix_delimiter()
                        }
                        _ => between_years,
                    };
                    let delimiter = output::style_text(delimiter);
                    if run.start == 0 && last.is_none() {
                        // What the caller put there has its own delimiter.
                        append_pieces(&mut output, delimiter);
                    } else if self.takes_delimiter(&next) {
                        append_meeting(&mut output, delimiter, collapse || meets_across);
                        meets_across = false;
                    }
                }
                is_open = next.is_empty();
                starts_blank |= !collapse && output.is_empty() && size == 1 && is_blank_link(&next);
                append_meeting(&mut output, next, !collapse && meets_across);
                meets_across = !group[run.start].item.prefix.is_empty();
                let length = output.len();
                self.append_suffixes(&mut group, run, &mut output);
                is_open &= output.len() == length;
            }
            meets_across |= size > 1;
            last = group.pop();
        }
        Joined {
            inlines: output,
            collapsed,
            is_open,
            takes_delimiter: takes_delimiter.unwrap_or(true),
            starts_blank,
            meets_across: collapse || meets_across,
        }
    }

    fn year_suffix(&self, piece: &Piece<'_>) -> Option<usize> {
        self.entries[piece.item.entry?].disambiguation.year_suffix
    }

    /// Whether the date of the item is a text, which has no year.
    fn has_text_date(&self, piece: &Piece<'_>) -> bool {
        piece.item.entry.is_some_and(|entry| {
            let date = self.entries[entry].item.date("issued");
            date.is_some_and(|date| date.literal.is_some())
        })
    }

    /// Neighbours from the same year, when the style collapses year suffixes,
    /// and single items otherwise.
    fn suffix_runs(&self, group: &[Piece<'_>]) -> Vec<Range<usize>> {
        let collapse = matches!(
            self.style.citation_options.collapse,
            Some(Collapse::YearSuffix | Collapse::YearSuffixRanged)
        );
        let mut runs: Vec<Range<usize>> = Vec::new();
        for (index, piece) in group.iter().enumerate() {
            match runs.last_mut() {
                Some(run)
                    if collapse
                        && !group[run.start].is_name()
                        && group[run.start].years == piece.years
                        && !self.has_text_date(piece) =>
                {
                    run.end = index + 1;
                }
                _ => runs.push(index..index + 1),
            }
        }
        runs
    }

    /// What stands between items of one year when year suffixes collapse.
    fn suffix_delimiter(&self) -> &str {
        let options = &self.style.citation_options;
        options
            .year_suffix_delimiter
            .as_deref()
            .or(options.cite_group_delimiter.as_deref())
            .unwrap_or(&self.style.citation.format.delimiter)
    }

    /// Append the items of a run after the first with only their suffixes.
    fn append_suffixes(
        &self,
        group: &mut [Piece<'_>],
        run: Range<usize>,
        output: &mut Vec<Inline>,
    ) {
        let options = &self.style.citation_options;
        let delimiter = self.suffix_delimiter();
        let ranged = options.collapse == Some(Collapse::YearSuffixRanged);
        let mut index = run.start + 1;
        while index < run.end {
            let mut end = index - 1;
            while ranged
                && end + 1 < run.end
                && self
                    .year_suffix(&group[end])
                    .zip(self.year_suffix(&group[end + 1]))
                    .is_some_and(|(left, right)| right == left + 1)
            {
                end += 1;
            }
            let delimiter = if end > index { "–" } else { delimiter };
            let end = if end > index { end } else { index };
            let piece = &mut group[end];
            piece.node.take_all_names();
            piece.node.keep_year_suffixes();
            if self.is_shown(piece) {
                let next = self.finished(piece);
                if !output.is_empty() && !is_separated(&next) {
                    append_pieces(output, output::style_text(delimiter));
                }
                append_pieces(output, next);
            }
            index = end + 1;
        }
    }

    /// A citation whose names are left out still links to its reference.
    fn is_shown(&self, piece: &Piece<'_>) -> bool {
        !piece.node.shows_nothing()
            || piece.is_affixed()
            || (self.link_citations && !piece.unprinted)
    }

    fn linked(&self, piece: &Piece<'_>, inlines: Vec<Inline>) -> Vec<Inline> {
        if self.link_citations && !piece.unprinted {
            vec![link(&format!("#ref-{}", piece.item.id), inlines)]
        } else {
            inlines
        }
    }

    /// An item with its prefix and suffix.
    fn finished(&self, piece: &Piece<'_>) -> Vec<Inline> {
        let core = piece.node.render(self.budget);
        let core = output::mark_quotations(core, self.locales, self.budget);
        if piece.is_name() {
            return core;
        }
        let core = self.linked(piece, core);
        let mut output = piece.item.prefix.clone();
        let suffix = &piece.item.suffix;
        // Spaces around a link without content become one, and punctuation
        // after it meets the prefix.
        let shows_link = output::past_empty_links(&core).is_empty() && !core.is_empty();
        let spaced = shows_link && matches!(output::first_character(suffix), Some(' ' | ',' | '.'));
        if !output.is_empty() && !spaced {
            append(&mut output, vec![Inline::Space]);
        }
        append(&mut output, core);
        if output::first_character(suffix).map_or(!suffix.is_empty(), char::is_alphanumeric) {
            append(&mut output, output::style_text(", "));
        }
        if piece.item.cite.locator.is_some() {
            append_pieces(&mut output, locator::pieces(suffix, self.budget));
        } else if spaced {
            output::append_across_links(&mut output, suffix.clone());
        } else {
            append(&mut output, suffix.clone());
        }
        output
    }

    pub(super) fn bibliography(&mut self) -> Result<Vec<RenderedEntry>, String> {
        let Some(area) = &self.style.bibliography else {
            return Ok(Vec::new());
        };
        let options = &self.style.bibliography_options;
        let budget = self.budget;
        let mut rendered = Vec::new();
        let mut before = None;
        for &index in &self.listed {
            let entry = &self.entries[index];
            let held = budget.held();
            let cite = Cite {
                first_note: self.first_notes[index],
                ..Cite::default()
            };
            let evaluate = |title_address: Option<String>| {
                let mut evaluator = Evaluator::new(
                    self.style,
                    self.locales,
                    budget,
                    entry,
                    &cite,
                    Mode::Bibliography,
                    area,
                );
                evaluator.links = self.link_bibliography;
                evaluator.title_address = title_address;
                evaluator.explicit_year_suffix = self.explicit_suffix;
                evaluator.undefined_macros = Some(&self.undefined_macros);
                let nodes = evaluator.sequence(&area.children);
                budget.check().map(|()| (evaluator, nodes))
            };
            let (mut evaluator, mut nodes) = evaluate(None)?;
            // An entry that does not show its address links its titles to it
            // or, without one, all of itself.
            let mut address = item_address(&entry.item).filter(|_| !evaluator.shows_address);
            if evaluator.shows_title {
                let address = address.take().filter(|_| self.link_bibliography);
                if address.is_some() {
                    (evaluator, nodes) = evaluate(address)?;
                }
            }
            if let Some(error) = evaluator.error {
                return Err(error);
            }
            self.warnings.append(&mut evaluator.warnings);
            if nodes.iter().all(Node::shows_nothing) {
                self.warnings.push(format!(
                    "Bibliography entry with no printed form: {}",
                    entry.item.id
                ));
            }
            let parts = nodes.iter().filter(|node| !node.is_empty()).count();
            if let Some(substitute) = &options.subsequent_author_substitute {
                match nodes
                    .iter_mut()
                    .find(|node| node.is_output())
                    .and_then(|node| node.leading_mut(Tag::Names))
                {
                    Some(target) => {
                        let count = count_names(target);
                        let people = evaluator.people.iter().take(count);
                        let mut names = people.map(|person| person.id).collect::<Vec<_>>();
                        // The last name behind an ellipsis is not among those.
                        if names.len() < count {
                            names.extend(evaluator.listed.last());
                        }
                        let text = if count == 0 {
                            target.plain(budget)
                        } else {
                            let mut texts = Vec::with_capacity(count);
                            name_texts(target, budget, &mut texts);
                            texts.join("\u{1}")
                        };
                        budget.texts(1 + count, substitute);
                        budget.check()?;
                        // An entry that is all link keeps its names, also where
                        // the document wants no links.
                        let rule = address.is_none().then_some(options.substitute_rule);
                        let shown = Repeated {
                            text,
                            names,
                            listed: std::mem::take(&mut evaluator.listed),
                        };
                        if let Some(before) = &mut before {
                            substitute_names(target, shown, before, substitute, rule);
                        } else {
                            before = Some(shown);
                        }
                    }
                    None => before = None,
                }
            }
            if let Some(address) = address.filter(|_| self.link_bibliography) {
                link_entry(&mut nodes, address, options.second_field_align, budget);
            }
            if area.format.strip_periods {
                for node in &mut nodes {
                    let mut inlines = node.render(budget);
                    strip_periods(&mut inlines);
                    *node = Node::Text(inlines);
                }
            }
            // The formatting of the layout covers its affixes.
            let format = &Format {
                prefix: area.format.prefix.clone(),
                suffix: area.format.suffix.clone(),
                display: area.format.display,
                quotes: area.format.quotes,
                ..Format::default()
            };
            let inlines = if options.second_field_align {
                aligned(nodes, format, budget)
            } else {
                // Pandoc has no use for a delimiter here.
                let mut inlines = Node::Join(String::new(), nodes).render(budget);
                finish_displayed(&mut inlines, format, parts == 1, budget)
            };
            let inlines = output::decorated(&area.format, trimmed(inlines));
            let inlines = recase_layout(&area.format, inlines);
            let mut inlines = output::mark_quotations(inlines, self.locales, budget);
            budget.check()?;
            output::move_punctuation(&mut inlines, self.locales);
            budget.release(held, budget::weight(&inlines));
            rendered.push(RenderedEntry {
                id: entry.item.id.clone(),
                inlines,
            });
        }
        Ok(rendered)
    }
}

fn trimmed(mut inlines: Vec<Inline>) -> Vec<Inline> {
    output::remove_last_spaces(&mut inlines);
    inlines
}

/// Add the affixes of the layout. A suffix goes into the last displayed part.
fn finish_displayed(
    inlines: &mut Vec<Inline>,
    format: &Format,
    alone: bool,
    budget: &Budget,
) -> Vec<Inline> {
    let displayed = |inline: &Inline| {
        matches!(inline, Inline::Span(attr, _)
            if attr.classes.iter().any(|class| class.starts_with("csl-")))
    };
    if !inlines.last().is_some_and(displayed) {
        return Node::Text(std::mem::take(inlines))
            .formatted(format, budget)
            .render(budget);
    }
    if let Some(Inline::Span(attr, children)) = inlines.first_mut()
        && attr.classes == ["csl-left-margin"]
    {
        append(children, vec![Inline::Space]);
    }
    if let Some(Inline::Span(attr, children)) = inlines.last_mut()
        && (!alone || attr.classes == ["csl-right-inline"])
    {
        append(children, output::style_text(&format.suffix));
        let prefix = Format {
            suffix: String::new(),
            ..format.clone()
        };
        return Node::Text(std::mem::take(inlines))
            .formatted(&prefix, budget)
            .render(budget);
    }
    Node::Text(std::mem::take(inlines))
        .formatted(format, budget)
        .render(budget)
}

/// The first field in the margin and the rest beside it.
fn aligned(nodes: Vec<Node>, format: &Format, budget: &Budget) -> Vec<Inline> {
    if nodes.iter().all(Node::is_empty) {
        return Vec::new();
    }
    let mut nodes = nodes.into_iter();
    let first = nodes.next().unwrap_or_default();
    let has_margin = !first.is_empty();
    let rest = nodes.collect::<Vec<_>>();
    let display = |display: Display| Format {
        display: Some(display),
        ..Format::default()
    };
    let mut margin = output::style_text(&format.prefix);
    append(&mut margin, first.render(budget));
    let boundary = output::last_character(&margin);
    // Only a repeated period should cross the alignment seam after its space.
    let preceding = if boundary == Some(' ') {
        output::last_character(&trimmed(margin.clone()))
    } else {
        boundary
    };
    append(&mut margin, vec![Inline::Space]);
    let mut body = Node::Join(String::new(), rest)
        .formatted(
            &Format {
                prefix: String::new(),
                ..format.clone()
            },
            budget,
        )
        .render(budget);
    let boundary = if boundary == Some(' ')
        && preceding == Some('.')
        && output::first_character(&body) == Some('.')
    {
        Some('.')
    } else {
        boundary
    };
    output::meet_across(boundary, &mut body);
    if !has_margin {
        margin.clear();
    }
    let mut output = Node::Text(margin)
        .formatted(&display(Display::LeftMargin), budget)
        .render(budget);
    let body = trimmed(body);
    if body.is_empty() {
        append(&mut output, output::style_text(&format.suffix));
    } else {
        output.push(span("csl-right-inline", body));
    }
    output
}

/// Append inlines to a text that they may meet before links without content.
fn append_meeting(output: &mut Vec<Inline>, next: Vec<Inline>, across_links: bool) {
    if across_links {
        output::append_across_links(output, next);
    } else {
        append_pieces(output, next);
    }
}

fn is_blank_link(inlines: &[Inline]) -> bool {
    !inlines.is_empty() && output::past_empty_links(inlines).is_empty()
}

/// Whether a text starts with punctuation that takes the place of a delimiter.
fn is_separated(inlines: &[Inline]) -> bool {
    matches!(output::first_character(inlines), Some(',' | ';' | '.'))
}

/// The end of a run of consecutive citation numbers.
fn run_end(pieces: &[Piece<'_>], start: usize) -> usize {
    let mut end = start;
    let in_range = |piece: &Piece<'_>| {
        // Only a number by itself makes a range.
        let mut rest = piece.node.clone();
        rest.take(Tag::CitationNumber);
        !piece.is_affixed() && rest.shows_nothing()
    };
    while end + 1 < pieces.len()
        && in_range(&pieces[end])
        && in_range(&pieces[end + 1])
        && pieces[end]
            .number
            .zip(pieces[end + 1].number)
            .is_some_and(|(left, right)| right == left + 1)
    {
        end += 1;
    }
    if end > start + 1 { end } else { start }
}

/// Items with the same names, brought together at the first of them. Only that
/// one is compared with later items.
fn grouped(pieces: Vec<Piece<'_>>) -> Vec<Vec<Piece<'_>>> {
    let mut groups: Vec<Vec<Piece<'_>>> = Vec::new();
    let mut known: HashMap<GroupKey, usize> = HashMap::new();
    for piece in pieces {
        let found = piece
            .groups
            .iter()
            .filter_map(|key| known.get(key).copied());
        let found = found.min();
        // An author on its own does not join citations before it.
        let found = found.filter(|_| !piece.is_name());
        if let Some(group) = found {
            groups[group].push(piece);
            continue;
        }
        for key in &piece.groups {
            known.entry(key.clone()).or_insert(groups.len());
        }
        groups.push(vec![piece]);
    }
    groups
}

fn count_names(node: &Node) -> usize {
    match node {
        Node::Tagged(Tag::Name, _) => 1,
        Node::Join(_, children) => children.iter().map(count_names).sum(),
        Node::Format(_, child)
        | Node::Tagged(_, child)
        | Node::Link(_, child)
        | Node::Date(_, child)
        | Node::Recased(_, child)
        | Node::NoCase(child) => count_names(child),
        Node::Empty | Node::Text(_) | Node::Blank => 0,
    }
}

/// The text of each name, without what stands around them.
fn name_texts(node: &Node, budget: &Budget, texts: &mut Vec<String>) {
    match node {
        Node::Tagged(Tag::Name, name) => texts.push(name.plain(budget)),
        Node::Join(_, children) => {
            for child in children {
                name_texts(child, budget, texts);
            }
        }
        Node::Format(_, child)
        | Node::Tagged(_, child)
        | Node::Link(_, child)
        | Node::Date(_, child)
        | Node::Recased(_, child)
        | Node::NoCase(child) => name_texts(child, budget, texts),
        Node::Empty | Node::Text(_) | Node::Blank => {}
    }
}

/// The names that were last spelled out, or the text that stood in for them.
struct Repeated {
    /// What the shown names look like, or the text that stood in for them.
    text: String,
    names: Vec<usize>,
    /// Everyone in the list, also those that "et al." stands for.
    listed: Vec<usize>,
}

/// Replace names that repeat those of the entries before.
fn substitute_names(
    target: &mut Node,
    shown: Repeated,
    before: &mut Repeated,
    substitute: &str,
    rule: Option<SubstituteRule>,
) {
    let names = &shown.names;
    let same_text = names.is_empty() == before.names.is_empty() && shown.text == before.text;
    let same_list = *names == before.names && shown.listed == before.listed;
    // Nothing stands between names that are gone.
    let vanishes = same_list && substitute.is_empty() && shown.listed.len() == names.len();
    let shared = shown
        .listed
        .iter()
        .zip(&before.listed)
        .take_while(|(left, right)| left == right)
        .count();
    let substitute = Node::text(substitute);
    if names.is_empty() {
        // Whatever stood in for the names is repeated.
        if same_text && rule.is_some() {
            *target = substitute.tagged(Tag::Names);
        }
    } else {
        match rule {
            Some(SubstituteRule::CompleteAll) if same_text => {
                replace_all_names(target, &mut Some(substitute));
            }
            Some(SubstituteRule::CompleteEach | SubstituteRule::PartialEach) if vanishes => {
                replace_all_names(target, &mut None);
            }
            Some(SubstituteRule::CompleteEach) if same_list => {
                replace_names(target, &substitute, &mut names.iter(), &|_| true);
            }
            Some(SubstituteRule::PartialEach) if shared > 0 => {
                let repeated = &before.listed[..shared];
                replace_names(target, &substitute, &mut names.iter(), &|name| {
                    repeated.contains(name)
                });
                return;
            }
            Some(SubstituteRule::PartialFirst) if shared > 0 => {
                replace_names(target, &substitute, &mut names[..1].iter(), &|_| true);
            }
            _ => {}
        }
    }
    *before = shown;
}

/// Replace the names that are accepted. `names` tells who they are.
fn replace_names(
    node: &mut Node,
    text: &Node,
    names: &mut std::slice::Iter<'_, usize>,
    accept: &dyn Fn(&usize) -> bool,
) {
    match node {
        Node::Tagged(Tag::Name, child) => {
            if names.next().is_some_and(accept) {
                **child = text.clone();
            }
        }
        Node::Join(_, children) => {
            // Nothing stands between names that are gone.
            let vanish = text.is_empty();
            let mut separator = None;
            for index in 0..children.len() {
                let gone = vanish && is_name(&children[index]);
                replace_names(&mut children[index], text, names, accept);
                if gone && children[index].is_empty() {
                    if let Some(before) = separator.filter(|before| before + 1 == index) {
                        children[before] = Node::Empty;
                    }
                    separator = Some(index + 1);
                } else if gone {
                    separator = None;
                }
            }
        }
        Node::Format(_, child)
        | Node::Tagged(_, child)
        | Node::Link(_, child)
        | Node::Date(_, child)
        | Node::Recased(_, child)
        | Node::NoCase(child) => replace_names(child, text, names, accept),
        Node::Empty | Node::Text(_) | Node::Blank => {}
    }
}

/// Put one text in the place of a whole list of names, which keeps its label.
fn replace_all_names(node: &mut Node, text: &mut Option<Node>) {
    match node {
        Node::Join(_, children) if children.iter().any(is_name) => {
            *node = text.take().unwrap_or_default();
        }
        Node::Join(_, children) => {
            for child in children {
                replace_all_names(child, text);
            }
        }
        Node::Format(_, child)
        | Node::Tagged(_, child)
        | Node::Link(_, child)
        | Node::Date(_, child)
        | Node::Recased(_, child)
        | Node::NoCase(child) => replace_all_names(child, text),
        Node::Empty | Node::Text(_) | Node::Blank => {}
    }
}

fn is_name(node: &Node) -> bool {
    matches!(node, Node::Tagged(Tag::Name, _))
}

/// The web address of an item.
fn item_address(item: &Item) -> Option<String> {
    ["DOI", "PMCID", "PMID", "URL"]
        .into_iter()
        .find_map(|name| {
            let value = match item.variables.get(name)? {
                super::item::Variable::Text(text) => text.clone(),
                super::item::Variable::Rich(inlines) => crate::layout::blocks::stringify(inlines),
                _ => return None,
            };
            identifier_url(name, &value)
        })
}

/// Link a whole entry. Punctuation does not meet across a part of it that has
/// no output.
fn link_entry(nodes: &mut Vec<Node>, address: String, second_field: bool, budget: &Budget) {
    if nodes.iter().all(Node::is_empty) {
        nodes.push(Node::Link(address, Box::new(Node::Empty)));
        return;
    }
    let first = nodes
        .iter()
        .position(|node| !node.is_empty())
        .map_or(0, |index| index + usize::from(second_field));
    let mut linked = Vec::new();
    let mut part = Vec::new();
    for node in nodes.split_off(first).into_iter().chain([Node::Empty]) {
        if !node.is_empty() {
            part.push(node);
            continue;
        }
        for inline in Node::Join(String::new(), std::mem::take(&mut part)).render(budget) {
            push_inline(&mut linked, inline);
        }
    }
    nodes.push(Node::Link(address, Box::new(Node::Text(linked))));
}
