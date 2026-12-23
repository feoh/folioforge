//! Rendering of whole citations and of the bibliography.

use super::disambiguate::Disambiguation;
use super::evaluate::{Cite, Entry, Evaluator, Mode, identifier_url, suffix_letters};
use super::item::Item;
use super::locale::{self, Locales};
use super::output::{self, Node, Tag, append, link, span};
use super::render_names::Person;
use super::sort;
use super::style::{Area, Collapse, Display, Format, Position, Style, SubstituteRule};
use super::{Abbreviations, output::localize_quotes};
use folio_core::model::{CitationMode, Inline};
use std::collections::HashMap;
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
}

pub(super) struct RenderedEntry {
    pub(super) id: String,
    pub(super) inlines: Vec<Inline>,
}

pub(super) struct Processor<'a> {
    pub(super) style: &'a Style,
    pub(super) locales: &'a Locales,
    pub(super) entries: Vec<Entry>,
    /// Position of each entry in the bibliography.
    pub(super) order: Vec<usize>,
    pub(super) link_citations: bool,
    pub(super) link_bibliography: bool,
    pub(super) warnings: Vec<String>,
    /// Sort keys of the entries inside a citation.
    citation_keys: Vec<Vec<Option<sort::Key>>>,
    explicit_suffix_in_citation: bool,
    explicit_suffix_in_bibliography: bool,
}

/// A citation item on its way into the citation.
struct Piece<'i> {
    item: &'i CitationItem,
    node: Node,
    /// Names as text, for grouping.
    names: String,
    /// The text without names and year suffix, for collapsing suffixes.
    year: String,
    number: Option<usize>,
}

impl Piece<'_> {
    fn is_plain(&self) -> bool {
        self.item.prefix.is_empty()
            && self.item.suffix.is_empty()
            && self.node.find(Tag::Locator).is_none()
    }
}

fn plain(node: &Node) -> String {
    crate::layout::blocks::stringify(&node.render())
}

impl<'a> Processor<'a> {
    /// Number the cited references and put them in bibliography order.
    pub(super) fn new(
        style: &'a Style,
        locales: &'a Locales,
        items: Vec<Item>,
        abbreviations: Rc<Abbreviations>,
    ) -> Result<Self, String> {
        let explicit = |area: &super::style::Area| {
            locale::mentions(&area.children, &style.macros, "year-suffix")
        };
        let mut processor = Self {
            style,
            locales,
            order: (0..items.len()).collect(),
            entries: items
                .into_iter()
                .enumerate()
                .map(|(index, item)| Entry {
                    item,
                    number: index + 1,
                    disambiguation: Disambiguation::default(),
                    abbreviations: Rc::clone(&abbreviations),
                })
                .collect(),
            link_citations: false,
            link_bibliography: true,
            warnings: Vec::new(),
            citation_keys: Vec::new(),
            explicit_suffix_in_citation: explicit(&style.citation),
            explicit_suffix_in_bibliography: style.bibliography.as_ref().is_some_and(explicit),
        };
        processor.sort_bibliography()?;
        Ok(processor)
    }

    fn sort_bibliography(&mut self) -> Result<(), String> {
        let bibliography = self.style.bibliography.as_ref();
        // Without a bibliography the citations set the order.
        let area = bibliography.unwrap_or(&self.style.citation);
        if !area.sort.is_empty() {
            let keys = self.keys(area)?;
            let mut sorted = (0..self.entries.len()).collect::<Vec<_>>();
            sorted.sort_by(|left, right| sort::compare(area, &keys[*left], &keys[*right]));
            for (position, entry) in sorted.into_iter().enumerate() {
                self.order[entry] = position;
                if bibliography.is_some() {
                    self.entries[entry].number = position + 1;
                }
            }
        }
        self.citation_keys = self.keys(&self.style.citation)?;
        Ok(())
    }

    fn keys(&self, area: &Area) -> Result<Vec<Vec<Option<sort::Key>>>, String> {
        let cite = Cite::default();
        self.entries
            .iter()
            .map(|entry| sort::keys(self.style, self.locales, area, entry, &cite))
            .collect()
    }

    fn evaluate_citation(&self, entry: usize, cite: &Cite) -> Result<(Node, Vec<Person>), String> {
        let area = &self.style.citation;
        let mut evaluator = Evaluator::new(
            self.style,
            self.locales,
            &self.entries[entry],
            cite,
            Mode::Citation,
            area,
        );
        evaluator.links = self.link_bibliography;
        evaluator.explicit_year_suffix = self.explicit_suffix_in_citation;
        let nodes = evaluator.sequence(&area.children);
        match evaluator.error {
            Some(error) => Err(error),
            None => Ok((Node::Join(String::new(), nodes), evaluator.people)),
        }
    }

    /// The text of a citation without locators and affixes.
    pub(super) fn plain_citation(
        &self,
        entry: usize,
        position: Position,
    ) -> Result<String, String> {
        let cite = Cite {
            position,
            ..Cite::default()
        };
        Ok(plain(&self.evaluate_citation(entry, &cite)?.0))
    }

    pub(super) fn people(&self, entry: usize, position: Position) -> Result<Vec<Person>, String> {
        let cite = Cite {
            position,
            ..Cite::default()
        };
        Ok(self.evaluate_citation(entry, &cite)?.1)
    }

    pub(super) fn citation(&mut self, items: &[CitationItem]) -> Result<RenderedCitation, String> {
        let mut pieces = Vec::with_capacity(items.len());
        let mut keys = Vec::with_capacity(items.len());
        for item in items {
            let (node, number) = match item.entry {
                Some(entry) => {
                    keys.push(self.citation_keys[entry].clone());
                    let (node, _) = self.evaluate_citation(entry, &item.cite)?;
                    (node, Some(self.entries[entry].number))
                }
                None => {
                    keys.push(vec![None; self.style.citation.sort.len()]);
                    let text = Inline::Str(format!("{}?", item.id));
                    (Node::Text(vec![Inline::Strong(vec![text])]), None)
                }
            };
            pieces.push(Piece {
                item,
                names: node.find(Tag::Names).map(plain).unwrap_or_default(),
                year: String::new(),
                node,
                number,
            });
        }
        let mut author = Vec::new();
        for (index, piece) in pieces.iter_mut().enumerate() {
            match piece.item.mode {
                CitationMode::NormalCitation => {}
                CitationMode::SuppressAuthor => {
                    piece.node.take(Tag::Names);
                }
                CitationMode::AuthorInText => {
                    let whole = piece.node.clone();
                    let names = piece.node.take(Tag::Names).unwrap_or_default();
                    if names.is_empty() {
                        piece.node = whole;
                    } else if index == 0 {
                        author = names.render();
                    }
                }
            }
            let mut year = piece.node.clone();
            year.take(Tag::Names);
            year.take(Tag::YearSuffix);
            piece.year = format!("{}{:?}", plain(&year), self.issued(piece.item.entry));
        }
        if !self.style.citation.sort.is_empty() && pieces.len() > 1 {
            let area = &self.style.citation;
            let mut paired = pieces.into_iter().zip(keys).collect::<Vec<_>>();
            paired.sort_by(|(_, left), (_, right)| sort::compare(area, left, right));
            pieces = paired.into_iter().map(|(piece, _)| piece).collect();
        }
        if author.is_empty() && pieces.iter().all(|piece| piece.node.is_empty()) {
            let ids = items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>();
            self.warnings
                .push(format!("Citation with no printed form: {}", ids.join(",")));
            return Ok(RenderedCitation {
                author,
                body: Vec::new(),
            });
        }
        let body = self.join_pieces(pieces);
        let format = &self.style.citation.format;
        if body.is_empty() {
            return Ok(RenderedCitation { author, body });
        }
        // The formatting of the layout covers its affixes.
        let mut whole = output::style_text(&format.prefix);
        append(&mut whole, body);
        append(&mut whole, output::style_text(&format.suffix));
        let whole = output::decorated(format, whole);
        Ok(RenderedCitation {
            author,
            body: trimmed(whole),
        })
    }

    fn issued(&self, entry: Option<usize>) -> Option<&[Vec<i64>]> {
        let date = self.entries[entry?].item.date("issued")?;
        Some(&date.parts)
    }

    fn join_pieces(&self, pieces: Vec<Piece<'_>>) -> Vec<Inline> {
        let options = &self.style.citation_options;
        let layout = &self.style.citation.format.delimiter;
        let by_names = options.cite_group_delimiter.is_some()
            || matches!(
                options.collapse,
                Some(Collapse::Year | Collapse::YearSuffix | Collapse::YearSuffixRanged)
            );
        let mut output = Vec::new();
        if !by_names {
            let ranges = options.collapse == Some(Collapse::CitationNumber);
            let after = options.after_collapse_delimiter.as_ref().unwrap_or(layout);
            let mut index = 0;
            let mut collapsed = false;
            while index < pieces.len() {
                if index > 0 {
                    let delimiter = if collapsed { after } else { layout };
                    append(&mut output, output::style_text(delimiter));
                }
                let end = if ranges {
                    run_end(&pieces, index)
                } else {
                    index
                };
                collapsed = end > index + 1;
                append(&mut output, self.finished(&pieces[index]));
                if collapsed {
                    append(&mut output, vec![Inline::Str("–".into())]);
                    append(&mut output, self.finished(&pieces[end]));
                    index = end;
                }
                index += 1;
            }
            return output;
        }
        let collapse = matches!(
            options.collapse,
            Some(Collapse::Year | Collapse::YearSuffix | Collapse::YearSuffixRanged)
        );
        let within = options.cite_group_delimiter.as_deref().unwrap_or(", ");
        let after = options.after_collapse_delimiter.as_ref().unwrap_or(layout);
        let groups = grouped(pieces);
        let mut previous_size = 0;
        for mut group in groups {
            if previous_size > 0 {
                let delimiter = if previous_size > 1 && collapse {
                    after
                } else {
                    layout
                };
                append(&mut output, output::style_text(delimiter));
            }
            previous_size = group.len();
            if collapse {
                for piece in group.iter_mut().skip(1) {
                    piece.node.take(Tag::Names);
                }
            }
            let located = group.iter().any(|piece| !piece.is_plain());
            let within = if located && collapse {
                after.as_str()
            } else {
                within
            };
            let mut index = 0;
            while index < group.len() {
                if index > 0 {
                    append(&mut output, output::style_text(within));
                }
                append(&mut output, self.finished(&group[index]));
                if matches!(
                    options.collapse,
                    Some(Collapse::YearSuffix | Collapse::YearSuffixRanged)
                ) {
                    index = self.collapse_suffixes(&group, index, &mut output);
                }
                index += 1;
            }
        }
        output
    }

    /// Append the year suffixes of the following items from the same year.
    /// Returns the index of the last item that this covers.
    fn collapse_suffixes(
        &self,
        group: &[Piece<'_>],
        first: usize,
        output: &mut Vec<Inline>,
    ) -> usize {
        let options = &self.style.citation_options;
        let suffix = |piece: &Piece<'_>| {
            piece
                .item
                .entry
                .and_then(|entry| self.entries[entry].disambiguation.year_suffix)
        };
        let mut last = first;
        while last + 1 < group.len()
            && group[last].is_plain()
            && group[last + 1].is_plain()
            && group[last + 1].year == group[first].year
            && suffix(&group[last + 1]).is_some()
            && suffix(&group[first]).is_some()
        {
            last += 1;
        }
        let delimiter = options
            .year_suffix_delimiter
            .as_deref()
            .or(options.cite_group_delimiter.as_deref())
            .unwrap_or(&self.style.citation.format.delimiter);
        let mut index = first + 1;
        while index <= last {
            let mut end = index;
            if options.collapse == Some(Collapse::YearSuffixRanged) {
                let consecutive =
                    |index: usize| suffix(&group[index]).zip(suffix(&group[index + 1]));
                let start = index - 1;
                end = start;
                while end < last && consecutive(end).is_some_and(|(a, b)| b == a + 1) {
                    end += 1;
                }
                if end < start + 2 {
                    end = index;
                } else {
                    append(output, vec![Inline::Str("–".into())]);
                    append(output, self.suffix_text(&group[end]));
                    index = end + 1;
                    continue;
                }
            }
            append(output, output::style_text(delimiter));
            append(output, self.suffix_text(&group[end]));
            index = end + 1;
        }
        last
    }

    fn suffix_text(&self, piece: &Piece<'_>) -> Vec<Inline> {
        let suffix = piece
            .item
            .entry
            .and_then(|entry| self.entries[entry].disambiguation.year_suffix)
            .map(suffix_letters)
            .unwrap_or_default();
        self.linked(piece, vec![Inline::Str(suffix)])
    }

    fn linked(&self, piece: &Piece<'_>, inlines: Vec<Inline>) -> Vec<Inline> {
        if self.link_citations && !inlines.is_empty() {
            vec![link(&format!("#ref-{}", piece.item.id), inlines)]
        } else {
            inlines
        }
    }

    /// An item with its prefix and suffix.
    fn finished(&self, piece: &Piece<'_>) -> Vec<Inline> {
        let core = self.linked(piece, piece.node.render());
        let mut output = piece.item.prefix.clone();
        if !output.is_empty() && !core.is_empty() {
            append(&mut output, vec![Inline::Space]);
        }
        append(&mut output, core);
        let suffix = piece.item.suffix.clone();
        if let Some(first) = output::first_character(&suffix) {
            if first.is_alphanumeric() {
                append(&mut output, output::style_text(", "));
            }
        } else if !suffix.is_empty() {
            append(&mut output, output::style_text(", "));
        }
        append(&mut output, suffix);
        output
    }

    pub(super) fn bibliography(&mut self) -> Result<Vec<RenderedEntry>, String> {
        let Some(area) = &self.style.bibliography else {
            return Ok(Vec::new());
        };
        let options = &self.style.bibliography_options;
        let cite = Cite::default();
        let mut sorted = (0..self.entries.len()).collect::<Vec<_>>();
        sorted.sort_unstable_by_key(|entry| self.order[*entry]);
        let mut rendered = Vec::new();
        let mut previous: Option<Node> = None;
        for index in sorted {
            let entry = &self.entries[index];
            let mut evaluator = Evaluator::new(
                self.style,
                self.locales,
                entry,
                &cite,
                Mode::Bibliography,
                area,
            );
            evaluator.links = self.link_bibliography;
            evaluator.explicit_year_suffix = self.explicit_suffix_in_bibliography;
            let mut nodes = evaluator.sequence(&area.children);
            if let Some(error) = evaluator.error {
                return Err(error);
            }
            if nodes.iter().all(Node::is_empty) {
                self.warnings.push(format!(
                    "Bibliography entry with no printed form: {}",
                    entry.item.id
                ));
            }
            if let Some(substitute) = &options.subsequent_author_substitute {
                let names = nodes.iter().find_map(|node| node.find(Tag::Names)).cloned();
                if let (Some(names), Some(previous)) = (&names, &previous)
                    && let Some(target) =
                        nodes.iter_mut().find_map(|node| node.find_mut(Tag::Names))
                {
                    substitute_names(
                        target,
                        &names_of(names),
                        &names_of(previous),
                        plain(names) == plain(previous),
                        substitute,
                        options.substitute_rule,
                    );
                }
                previous = names;
            }
            if self.link_bibliography {
                link_title(&mut nodes, &entry.item, options.second_field_align);
            }
            let format = &area.format;
            let inlines = if options.second_field_align {
                aligned(nodes, format)
            } else {
                let mut inlines = Node::Join(format.delimiter.clone(), nodes).render();
                finish_displayed(&mut inlines, format)
            };
            rendered.push(RenderedEntry {
                id: entry.item.id.clone(),
                inlines: localize_quotes(trimmed(inlines), self.locales),
            });
        }
        Ok(rendered)
    }
}

fn trimmed(mut inlines: Vec<Inline>) -> Vec<Inline> {
    while output::last_character(&inlines) == Some(' ') {
        output::remove_last(&mut inlines);
    }
    inlines
}

/// Add the affixes of the layout. A suffix goes into the last displayed part.
fn finish_displayed(inlines: &mut Vec<Inline>, format: &Format) -> Vec<Inline> {
    if let Some(Inline::Span(attr, children)) = inlines.first_mut()
        && attr.classes == ["csl-left-margin"]
    {
        append(children, vec![Inline::Space]);
    }
    if let Some(Inline::Span(attr, children)) = inlines.last_mut()
        && attr.classes.iter().any(|class| class.starts_with("csl-"))
    {
        append(children, output::style_text(&format.suffix));
        let prefix = Format {
            suffix: String::new(),
            ..format.clone()
        };
        return Node::Text(std::mem::take(inlines))
            .formatted(&prefix)
            .render();
    }
    Node::Text(std::mem::take(inlines))
        .formatted(format)
        .render()
}

/// The first field in the margin and the rest beside it.
fn aligned(nodes: Vec<Node>, format: &Format) -> Vec<Inline> {
    let mut nodes = nodes.into_iter().skip_while(Node::is_empty);
    let first = nodes.next().unwrap_or_default();
    let rest = nodes.collect::<Vec<_>>();
    let display = |display: Display| Format {
        display: Some(display),
        ..Format::default()
    };
    let mut margin = output::style_text(&format.prefix);
    append(&mut margin, first.render());
    append(&mut margin, vec![Inline::Space]);
    let body = Node::Join(format.delimiter.clone(), rest)
        .formatted(&Format {
            prefix: String::new(),
            ..format.clone()
        })
        .render();
    let mut output = Node::Text(margin)
        .formatted(&display(Display::LeftMargin))
        .render();
    let body = trimmed(body);
    if !body.is_empty() {
        output.push(span("csl-right-inline", body));
    }
    output
}

/// The end of a run of consecutive citation numbers.
fn run_end(pieces: &[Piece<'_>], start: usize) -> usize {
    let mut end = start;
    while end + 1 < pieces.len()
        && pieces[end].is_plain()
        && pieces[end + 1].is_plain()
        && pieces[end]
            .number
            .zip(pieces[end + 1].number)
            .is_some_and(|(left, right)| right == left + 1)
    {
        end += 1;
    }
    if end > start + 1 { end } else { start }
}

/// Items with the same names, brought together at the first of them.
fn grouped(pieces: Vec<Piece<'_>>) -> Vec<Vec<Piece<'_>>> {
    let mut groups: Vec<Vec<Piece<'_>>> = Vec::new();
    let mut by_names: HashMap<String, usize> = HashMap::new();
    for piece in pieces {
        // Without names only references that differ by a suffix belong together.
        let named = !piece.names.is_empty() || piece.node.find(Tag::YearSuffix).is_some();
        let known = (named && piece.item.prefix.is_empty())
            .then(|| by_names.get(&piece.names).copied())
            .flatten();
        match known {
            Some(group) => groups[group].push(piece),
            None => {
                if named {
                    by_names.insert(piece.names.clone(), groups.len());
                }
                groups.push(vec![piece]);
            }
        }
    }
    groups
}

fn names_of(node: &Node) -> Vec<String> {
    let mut names = Vec::new();
    collect_names(node, &mut names);
    names
}

fn collect_names(node: &Node, names: &mut Vec<String>) {
    match node {
        Node::Tagged(Tag::Name, _) => names.push(plain(node)),
        Node::Join(_, children) => {
            for child in children {
                collect_names(child, names);
            }
        }
        Node::Format(_, child)
        | Node::Tagged(_, child)
        | Node::Link(_, child)
        | Node::NoCase(child) => collect_names(child, names),
        Node::Empty | Node::Text(_) => {}
    }
}

/// Replace names that repeat those of the entry before.
fn substitute_names(
    target: &mut Node,
    names: &[String],
    previous: &[String],
    same: bool,
    substitute: &str,
    rule: SubstituteRule,
) {
    let text = Node::text(substitute);
    let shared = names
        .iter()
        .zip(previous)
        .take_while(|(left, right)| left == right)
        .count();
    match rule {
        SubstituteRule::CompleteAll if same => {
            if names.is_empty() {
                *target = text.tagged(Tag::Names);
            } else {
                replace_all_names(target, &mut Some(text));
            }
        }
        SubstituteRule::CompleteEach if same => {
            replace_names(target, &text, &mut usize::MAX.clone())
        }
        SubstituteRule::PartialEach => replace_names(target, &text, &mut shared.clone()),
        SubstituteRule::PartialFirst => replace_names(target, &text, &mut shared.min(1)),
        SubstituteRule::CompleteAll | SubstituteRule::CompleteEach => {}
    }
}

fn replace_names(node: &mut Node, text: &Node, count: &mut usize) {
    if *count == 0 {
        return;
    }
    match node {
        Node::Tagged(Tag::Name, child) => {
            **child = text.clone();
            *count -= 1;
        }
        Node::Join(_, children) => {
            for child in children {
                replace_names(child, text, count);
            }
        }
        Node::Format(_, child)
        | Node::Tagged(_, child)
        | Node::Link(_, child)
        | Node::NoCase(child) => replace_names(child, text, count),
        Node::Empty | Node::Text(_) => {}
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
        | Node::NoCase(child) => replace_all_names(child, text),
        Node::Empty | Node::Text(_) => {}
    }
}

fn is_name(node: &Node) -> bool {
    matches!(node, Node::Tagged(Tag::Name, _))
}

fn has_link(node: &Node) -> bool {
    match node {
        Node::Link(..) => true,
        Node::Join(_, children) => children.iter().any(has_link),
        Node::Format(_, child) | Node::Tagged(_, child) | Node::NoCase(child) => has_link(child),
        Node::Empty | Node::Text(_) => false,
    }
}

/// Link the title, or the whole entry without one, when the entry has an
/// address that the style does not show.
fn link_title(nodes: &mut Vec<Node>, item: &Item, second_field: bool) {
    if nodes.iter().any(has_link) {
        return;
    }
    let url = ["DOI", "PMCID", "PMID", "URL"]
        .into_iter()
        .find_map(|name| {
            let value = match item.variables.get(name)? {
                super::item::Variable::Text(text) => text.clone(),
                super::item::Variable::Rich(inlines) => crate::layout::blocks::stringify(inlines),
                _ => return None,
            };
            identifier_url(name, &value)
        });
    let Some(url) = url else {
        return;
    };
    if nodes.iter().all(Node::is_empty) {
        nodes.push(Node::Link(url, Box::new(Node::Empty)));
        return;
    }
    match nodes.iter_mut().find_map(|node| node.find_mut(Tag::Title)) {
        Some(title) => *title = Node::Link(url, Box::new(std::mem::take(title))),
        None => {
            let first = nodes
                .iter()
                .position(|node| !node.is_empty())
                .map_or(0, |index| index + usize::from(second_field));
            let whole = nodes.split_off(first);
            nodes.push(Node::Link(url, Box::new(Node::Join(String::new(), whole))));
        }
    }
}
