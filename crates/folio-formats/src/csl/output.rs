//! Rendered citation text: joining with CSL's punctuation rules, formatting
//! and quotation marks.

use super::budget::Budget;
use super::evaluate::strip_periods;
use super::item::Date;
use super::locale::Locales;
use super::markup::{may_merge, push_inline};
use super::render_names::is_spaced_script;
use super::style::{Display, Format, Vertical};
use super::text_case::{self, TextCase};
use folio_core::model::{Attr, Inline};
use std::rc::Rc;

/// A part of the output that later steps have to find again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Tag {
    /// The output of a `cs:names` element, with whatever substituted it.
    Names,
    /// The names of one variable or all that substitutes them, with the number
    /// of the settings that they are shown with.
    Listed(usize),
    /// One name inside a `cs:names` element.
    Name,
    /// The year or date that a year suffix belongs to.
    Year,
    YearSuffix,
    CitationNumber,
    Locator,
}

/// How to change a text when it is written.
#[derive(Clone, Copy, Debug)]
pub(super) struct Recasing {
    pub(super) case: Option<TextCase>,
    pub(super) strips: bool,
    pub(super) english: bool,
    /// Whether the last word may be that of a title.
    pub(super) ends: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) enum Node {
    #[default]
    Empty,
    Text(Vec<Inline>),
    /// What a date without any of its parts leaves, or an empty type. It has no
    /// text, but it is output: it takes the place of a substitute and links to its reference.
    Blank,
    /// The output of a date that is not a text.
    Date(Rc<Date>, Box<Node>),
    /// Children joined by a delimiter.
    Join(String, Vec<Node>),
    Format(Box<Format>, Box<Node>),
    Tagged(Tag, Box<Node>),
    Link(String, Box<Node>),
    Recased(Recasing, Box<Node>),
    /// Names that a later change of case must leave alone.
    NoCase(Box<Node>),
}

pub(super) fn span(class: &str, inlines: Vec<Inline>) -> Inline {
    Inline::Span(
        Attr {
            classes: vec![class.to_owned()],
            ..Attr::empty()
        },
        inlines,
    )
}

/// Text of a style or locale, which may hold CSL JSON markup.
pub(super) fn style_text(text: &str) -> Vec<Inline> {
    if !super::markup::has_markup(text) {
        return super::text_inlines(&super::markup::add_narrow_space(text.to_owned()));
    }
    super::markup::inlines(text).unwrap_or_else(|_| super::text_inlines(text))
}

impl Node {
    pub(super) fn text(text: &str) -> Self {
        if text.is_empty() {
            Self::Empty
        } else {
            Self::Text(style_text(text))
        }
    }

    pub(super) fn formatted(self, format: &Format, budget: &Budget) -> Self {
        if !self.is_output() || !budget.format(format) {
            return Self::Empty;
        }
        match self.only_link() {
            // An address that the affixes complete is linked with them.
            Some(url)
                if budget.copy(url.len())
                    && format!("{}{}", format.prefix, self.plain(budget))
                        .eq_ignore_ascii_case(url) =>
            {
                let url = url.to_owned();
                let inner = Self::Format(Box::new(format.clone()), Box::new(self.without_links()));
                Self::Link(url, Box::new(inner))
            }
            _ => Self::Format(Box::new(format.clone()), Box::new(self)),
        }
    }

    /// Whether later steps may look at this: a names element that found nobody
    /// still has its place.
    pub(super) fn is_output(&self) -> bool {
        !self.is_empty() || self.find(Tag::Names).is_some()
    }

    pub(super) fn plain(&self, budget: &Budget) -> String {
        crate::layout::blocks::stringify(&self.render(budget))
    }

    /// The values that the output is made of, without the affixes and
    /// delimiters around them, which do not tell references apart.
    pub(super) fn values(&self, budget: &Budget, values: &mut String) {
        match self {
            Self::Empty => {}
            Self::Blank => values.push('\u{3}'),
            Self::Text(inlines) => {
                if budget.inlines(inlines) && !inlines.is_empty() {
                    values.push_str(&text_without_marks(inlines));
                    values.push('\u{3}');
                }
            }
            Self::Join(_, children) => {
                for child in children {
                    child.values(budget, values);
                }
            }
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::Date(_, child)
            | Self::Recased(_, child)
            | Self::NoCase(child) => child.values(budget, values),
        }
    }

    /// The number of parts in the output.
    pub(super) fn size(&self) -> usize {
        1 + match self {
            Self::Empty | Self::Text(_) | Self::Blank => 0,
            Self::Join(_, children) => children.iter().map(Self::size).sum(),
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::Date(_, child)
            | Self::Recased(_, child)
            | Self::NoCase(child) => child.size(),
        }
    }

    /// The address when the whole output is one link.
    fn only_link(&self) -> Option<&str> {
        match self {
            Self::Link(url, _) => Some(url),
            Self::Join(_, children) => {
                let mut filled = children.iter().filter(|child| !child.is_empty());
                match (filled.next(), filled.next()) {
                    (Some(only), None) => only.only_link(),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn without_links(self) -> Self {
        match self {
            Self::Link(_, child) => *child,
            Self::Join(delimiter, children) => Self::Join(
                delimiter,
                children.into_iter().map(Self::without_links).collect(),
            ),
            other => other,
        }
    }

    pub(super) fn tagged(self, tag: Tag) -> Self {
        if self.is_empty() {
            Self::Empty
        } else {
            Self::Tagged(tag, Box::new(self))
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        match self {
            Self::Empty => true,
            Self::Text(inlines) => inlines.is_empty(),
            Self::Blank => false,
            Self::Join(_, children) => children.iter().all(Self::is_empty),
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::Date(_, child)
            | Self::Recased(_, child)
            | Self::NoCase(child) => child.is_empty(),
        }
    }

    /// Collect the texts in front of the first date. Tells whether there is a
    /// date.
    pub(super) fn before_date(&self, budget: &Budget, texts: &mut String) -> bool {
        match self {
            Self::Date(..) => true,
            Self::Empty | Self::Blank => false,
            Self::Text(_) => {
                texts.push_str(&self.plain(budget));
                texts.push('\u{3}');
                false
            }
            Self::Join(_, children) => {
                let mut children = children.iter();
                children.any(|child| child.before_date(budget, texts))
            }
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::Recased(_, child)
            | Self::NoCase(child) => child.before_date(budget, texts),
        }
    }

    /// Whether nothing of the output would show.
    pub(super) fn shows_nothing(&self) -> bool {
        match self {
            Self::Blank => true,
            Self::Join(_, children) => children.iter().all(Self::shows_nothing),
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::Date(_, child)
            | Self::Recased(_, child)
            | Self::NoCase(child) => child.shows_nothing(),
            Self::Empty | Self::Text(_) => self.is_empty(),
        }
    }

    /// The first part with a tag.
    pub(super) fn find(&self, tag: Tag) -> Option<&Self> {
        match self {
            Self::Tagged(own, _) if *own == tag => Some(self),
            Self::Join(_, children) => children.iter().find_map(|child| child.find(tag)),
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::Date(_, child)
            | Self::Recased(_, child)
            | Self::NoCase(child) => child.find(tag),
            Self::Empty | Self::Text(_) | Self::Blank => None,
        }
    }

    pub(super) fn find_mut(&mut self, tag: Tag) -> Option<&mut Self> {
        if matches!(self, Self::Tagged(own, _) if *own == tag) {
            return Some(self);
        }
        match self {
            Self::Join(_, children) => children.iter_mut().find_map(|child| child.find_mut(tag)),
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::Date(_, child)
            | Self::Recased(_, child)
            | Self::NoCase(child) => child.find_mut(tag),
            Self::Empty | Self::Text(_) | Self::Blank => None,
        }
    }

    /// The first part with output, if it has a tag.
    pub(super) fn leading_mut(&mut self, tag: Tag) -> Option<&mut Self> {
        if matches!(self, Self::Tagged(own, _) if *own == tag) {
            return Some(self);
        }
        match self {
            Self::Join(_, children) => {
                let first = children.iter_mut().find(|child| child.is_output());
                first.and_then(|child| child.leading_mut(tag))
            }
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::Date(_, child)
            | Self::Recased(_, child)
            | Self::NoCase(child) => child.leading_mut(tag),
            Self::Empty | Self::Text(_) | Self::Blank => None,
        }
    }

    /// The first names, by which items group, and the number of lists in them.
    pub(super) fn first_listed(&self) -> Option<(&Self, usize)> {
        fn lists(node: &Node) -> usize {
            match node {
                Node::Tagged(Tag::Listed(_), child) => lists(child).max(1),
                Node::Join(_, children) => children.iter().map(lists).sum(),
                Node::Format(_, child)
                | Node::Tagged(_, child)
                | Node::Link(_, child)
                | Node::Date(_, child)
                | Node::Recased(_, child)
                | Node::NoCase(child) => lists(child),
                Node::Empty | Node::Text(_) | Node::Blank => 0,
            }
        }
        match self {
            Self::Tagged(Tag::Listed(_), _) => Some((self, lists(self))),
            Self::Join(_, children) => children.iter().find_map(Self::first_listed),
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::Date(_, child)
            | Self::Recased(_, child)
            | Self::NoCase(child) => child.first_listed(),
            Self::Empty | Self::Text(_) | Self::Blank => None,
        }
    }

    /// Whether what stands in for these names has a format or several parts.
    /// Such a text is in the language of its reference. The format of the
    /// names element itself does not count.
    pub(super) fn has_language(&self) -> bool {
        fn is_styled(node: &Node) -> bool {
            match node {
                Node::Recased(..) => !node.is_empty(),
                Node::Format(format, child) => {
                    let plain = Format {
                        delimiter: format.delimiter.clone(),
                        has_delimiter: format.has_delimiter,
                        ..Format::default()
                    };
                    !child.is_empty() && (**format != plain || is_styled(child))
                }
                Node::Join(delimiter, children) => {
                    let shown = children.iter().filter(|child| !child.is_empty()).count();
                    shown > 1
                        || (shown == 1 && children.len() == 1 && !delimiter.is_empty())
                        || children.iter().any(is_styled)
                }
                Node::Tagged(_, child)
                | Node::Link(_, child)
                | Node::Date(_, child)
                | Node::NoCase(child) => is_styled(child),
                Node::Empty | Node::Text(_) | Node::Blank => false,
            }
        }
        self.first_listed().is_some_and(|(unit, _)| is_styled(unit))
    }

    /// Whether these names substitute others and stand among text, or in a
    /// format or delimiter of their own.
    pub(super) fn is_dressed(&self) -> bool {
        fn is_bare(node: &Node) -> bool {
            match node {
                Node::Tagged(Tag::Listed(_), _) => true,
                Node::Join(_, children) => {
                    let mut shown = children.iter().filter(|child| !child.is_empty());
                    shown.next().is_some_and(is_bare) && shown.next().is_none()
                }
                Node::Format(format, child) => **format == Format::default() && is_bare(child),
                Node::Tagged(_, child) | Node::NoCase(child) => is_bare(child),
                Node::Link(..)
                | Node::Date(..)
                | Node::Recased(..)
                | Node::Empty
                | Node::Text(_)
                | Node::Blank => false,
            }
        }
        match self {
            Self::Tagged(Tag::Listed(_), child) => {
                child.first_listed().is_some() && !is_bare(child)
            }
            _ => false,
        }
    }

    fn listed_mut(&mut self, accept: &dyn Fn(&Self) -> bool) -> Option<&mut Self> {
        if matches!(self, Self::Tagged(Tag::Listed(_), _)) && accept(self) {
            return Some(self);
        }
        match self {
            Self::Join(_, children) => {
                let mut children = children.iter_mut();
                children.find_map(|child| child.listed_mut(accept))
            }
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::Date(_, child)
            | Self::Recased(_, child)
            | Self::NoCase(child) => child.listed_mut(accept),
            Self::Empty | Self::Text(_) | Self::Blank => None,
        }
    }

    /// Take the first names out of the output, wherever the style shows them
    /// in the same way.
    pub(super) fn take_author(&mut self, budget: &Budget) -> Option<Self> {
        let author = std::mem::take(self.listed_mut(&|_| true)?);
        let Self::Tagged(tag, _) = &author else {
            return None;
        };
        let text = author.plain(budget);
        let is_same = |node: &Self| {
            matches!(node, Self::Tagged(own, _) if own == tag) && node.plain(budget) == text
        };
        while let Some(repeated) = self.listed_mut(&is_same) {
            *repeated = Self::Empty;
        }
        Some(author)
    }

    pub(super) fn take_all_names(&mut self) {
        while self.take(Tag::Names).is_some() {}
    }

    /// Reduce every date to its year suffix, without the formatting around both.
    pub(super) fn keep_year_suffixes(&mut self) {
        match self {
            Self::Date(_, child) => *self = child.take(Tag::YearSuffix).unwrap_or_default(),
            Self::Join(_, children) => children.iter_mut().for_each(Self::keep_year_suffixes),
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::Recased(_, child)
            | Self::NoCase(child) => child.keep_year_suffixes(),
            Self::Empty | Self::Text(_) | Self::Blank => {}
        }
    }

    /// The dates in the output, in their order.
    pub(super) fn dates<'n>(&'n self, dates: &mut Vec<&'n Date>) {
        match self {
            Self::Date(date, _) => dates.push(date),
            Self::Join(_, children) => {
                for child in children {
                    child.dates(dates);
                }
            }
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::Recased(_, child)
            | Self::NoCase(child) => child.dates(dates),
            Self::Empty | Self::Text(_) | Self::Blank => {}
        }
    }

    /// Take the first part with a tag out of the output.
    pub(super) fn take(&mut self, tag: Tag) -> Option<Self> {
        self.find_mut(tag).map(std::mem::take)
    }

    pub(super) fn render(&self, budget: &Budget) -> Vec<Inline> {
        match self {
            Self::Empty | Self::Blank => Vec::new(),
            Self::Text(inlines) if budget.inlines(inlines) => inlines.clone(),
            Self::Text(_) => Vec::new(),
            Self::Join(delimiter, children) => {
                if !budget.text(delimiter) {
                    return Vec::new();
                }
                let delimiter = style_text(delimiter);
                let mut output = Vec::new();
                for child in children {
                    let child = child.render(budget);
                    if !budget.append(&child) {
                        return Vec::new();
                    }
                    if child.is_empty() {
                        continue;
                    }
                    let separated = matches!(first_character(&child), Some(',' | ';' | '.'));
                    if !output.is_empty() && !separated {
                        if !budget.inlines(&delimiter) {
                            return Vec::new();
                        }
                        append(&mut output, delimiter.clone());
                    }
                    append(&mut output, child);
                }
                output
            }
            Self::Format(format, child) => {
                let content = child.render(budget);
                if !budget.append(&content)
                    || !budget.text(&format.prefix)
                    || !budget.text(&format.suffix)
                {
                    return Vec::new();
                }
                apply_format(format, content)
            }
            Self::Tagged(_, child) | Self::Date(_, child) => child.render(budget),
            Self::Recased(recasing, child) => {
                let mut inlines = child.render(budget);
                if !budget.append(&inlines) {
                    return Vec::new();
                }
                if recasing.strips {
                    strip_periods(&mut inlines);
                }
                match recasing.case {
                    Some(case) => text_case::apply(case, inlines, recasing.english, recasing.ends),
                    None => inlines,
                }
            }
            Self::NoCase(child) => vec![span("nocase", child.render(budget))],
            Self::Link(url, child) => {
                let children = child.render(budget);
                if !budget.copy(url.len()) {
                    return Vec::new();
                }
                // An entry without output still links to its address.
                if children.is_empty() && !matches!(**child, Self::Empty) {
                    children
                } else {
                    vec![link(url, children)]
                }
            }
        }
    }
}

pub(super) fn link(url: &str, children: Vec<Inline>) -> Inline {
    Inline::Link(
        Attr::empty(),
        children,
        folio_core::model::Target {
            url: url.to_owned(),
            title: String::new(),
        },
    )
}

/// Wrap content in its formatting, quotation marks and affixes.
fn apply_format(format: &Format, content: Vec<Inline>) -> Vec<Inline> {
    if content.is_empty() {
        return content;
    }
    let mut content = decorated(format, content);
    if format.quotes {
        content = vec![Inline::Quoted(
            folio_core::model::QuoteType::DoubleQuote,
            content,
        )];
    }
    let bare = format.prefix.is_empty() && format.suffix.is_empty() && content.len() == 1;
    let output = if bare {
        content
    } else {
        let mut output = style_text(&format.prefix);
        append(&mut output, content);
        append(&mut output, style_text(&format.suffix));
        output
    };
    match format.display {
        None => output,
        Some(display) => vec![span(
            match display {
                Display::Block => "csl-block",
                Display::LeftMargin => "csl-left-margin",
                Display::RightInline => "csl-right-inline",
                Display::Indent => "csl-indent",
            },
            output,
        )],
    }
}

/// Whether all letters are from scripts without spaces, such as Chinese.
fn is_never_slanted(content: &[Inline]) -> bool {
    let text = crate::layout::blocks::stringify(content);
    text.contains(char::is_alphabetic) && !text.contains(is_spaced_script)
}

/// Formatting without quotation marks, affixes and display.
pub(super) fn decorated(format: &Format, mut content: Vec<Inline>) -> Vec<Inline> {
    if format.italic == Some(true) && !is_never_slanted(&content) {
        content = vec![Inline::Emph(content)];
    }
    if format.small_caps == Some(true) {
        content = vec![Inline::SmallCaps(content)];
    }
    if format.bold == Some(true) {
        content = vec![Inline::Strong(content)];
    }
    if format.underline == Some(true) {
        content = vec![Inline::Underline(content)];
    } else if format.underline == Some(false) {
        content = vec![span("nodecoration", content)];
    }
    match format.vertical {
        Some(Vertical::Superscript) => vec![Inline::Superscript(content)],
        Some(Vertical::Subscript) => vec![Inline::Subscript(content)],
        Some(Vertical::Baseline) | None => content,
    }
}

/// Append inlines, resolving the punctuation that meets at the boundary.
pub(super) fn append(output: &mut Vec<Inline>, mut next: Vec<Inline>) {
    let merges = |pair: &[Inline]| may_merge(&pair[0], &pair[1]);
    if output.is_empty() && !next.windows(2).any(merges) {
        *output = next;
        return;
    }
    while let (Some(left), Some(right)) = (last_character(output), first_character(&next)) {
        match meet(left, right) {
            Meeting::Keep => break,
            Meeting::DropRight => remove_first(&mut next, left),
            Meeting::DropLeft => remove_last(output),
        }
    }
    for inline in next {
        push_inline(output, inline);
    }
}

/// Append already assembled citation pieces, merging only at the seam.
/// Adjacent strings inside `next` may be distinct pieces after a locator.
pub(super) fn append_pieces(output: &mut Vec<Inline>, mut next: Vec<Inline>) {
    if output.is_empty() {
        *output = next;
        return;
    }
    if next.first().is_some_and(is_empty_link) {
        append_after(output, Vec::new(), next);
        return;
    }
    let merges = meet_seam(output, &mut next);
    extend_pieces(output, next, merges);
}

/// Resolve the punctuation that meets between two texts. Returns whether the
/// strings on both sides then belong together.
fn meet_seam(output: &mut Vec<Inline>, next: &mut Vec<Inline>) -> bool {
    let is_string = |inline: Option<&Inline>| matches!(inline, Some(Inline::Str(_)));
    while let (Some(left), Some(right)) = (last_character(output), first_character(next)) {
        match meet(left, right) {
            Meeting::Keep => break,
            Meeting::DropRight => {
                let string = is_string(next.first());
                let length = next.len();
                remove_first(next, left);
                if string && next.len() < length && is_string(next.first()) {
                    return false;
                }
            }
            Meeting::DropLeft => {
                let string = is_string(output.last());
                let length = output.len();
                remove_last(output);
                if string && output.len() < length && is_string(output.last()) {
                    return false;
                }
            }
        }
    }
    true
}

fn extend_pieces(output: &mut Vec<Inline>, next: Vec<Inline>, merges: bool) {
    let mut next = next.into_iter();
    if merges && let Some(first) = next.next() {
        push_inline(output, first);
    }
    output.extend(next);
}

/// Join the items and delimiters of a citation. Punctuation meets between
/// neighbours only: a part that gives way keeps those around it apart. Links
/// without content do not hide the text of their own part.
pub(super) fn meet_in_turn(mut parts: Vec<Vec<Inline>>) -> Vec<Inline> {
    parts.retain(|part| !part.is_empty());
    let mut merging = vec![false; parts.len()];
    for index in 1..parts.len() {
        let (before, after) = parts.split_at_mut(index);
        merging[index] = meet_across_links(&mut before[index - 1], &mut after[0]);
    }
    let mut output = Vec::new();
    for (part, merges) in parts.into_iter().zip(merging) {
        extend_pieces(&mut output, part, merges);
    }
    output
}

fn is_text(inline: &Inline) -> bool {
    !is_empty_link(inline)
}

/// The text after links without content.
pub(super) fn past_empty_links(inlines: &[Inline]) -> &[Inline] {
    let start = inlines.iter().position(is_text);
    &inlines[start.unwrap_or(inlines.len())..]
}

/// Move the links without content at the end to the start of `links`.
fn take_last_links(inlines: &mut Vec<Inline>, links: &mut Vec<Inline>) {
    let end = inlines.iter().rposition(is_text).map_or(0, |last| last + 1);
    links.splice(..0, inlines.split_off(end));
}

/// Remove the spaces at the end, also before links without content.
pub(super) fn remove_last_spaces(inlines: &mut Vec<Inline>) {
    let mut links = Vec::new();
    loop {
        take_last_links(inlines, &mut links);
        if last_character(inlines) != Some(' ') {
            break;
        }
        remove_last(inlines);
    }
    inlines.extend(links);
}

/// Append an affix of the layout, or what it stands before. Its punctuation
/// meets the text beyond links without content.
pub(super) fn append_across_links(output: &mut Vec<Inline>, mut next: Vec<Inline>) {
    let merges = meet_across_links(output, &mut next);
    extend_pieces(output, next, merges);
}

/// Resolve the punctuation that meets between two texts, whatever links
/// without content stand between them. Returns whether the strings on both
/// sides then belong together.
fn meet_across_links(output: &mut Vec<Inline>, next: &mut Vec<Inline>) -> bool {
    let mut text = std::mem::take(next);
    let mut links = Vec::new();
    let mut merges = true;
    // Text beyond a link comes into reach when all on this side of it is gone.
    loop {
        take_last_links(output, &mut links);
        let start = text.iter().position(is_text).unwrap_or(text.len());
        links.extend(text.drain(..start));
        merges &= meet_seam(output, &mut text);
        let reached = |inline: Option<&Inline>| inline.is_none_or(is_text);
        if reached(output.last()) && reached(text.first()) {
            break;
        }
    }
    merges &= links.is_empty();
    next.append(&mut links);
    next.append(&mut text);
    merges
}

/// Append inlines that follow links without content.
fn append_after(output: &mut Vec<Inline>, mut links: Vec<Inline>, mut next: Vec<Inline>) {
    let start = next.iter().position(is_text).unwrap_or(next.len());
    let mut rest = next.split_off(start);
    links.extend(next);
    if links.is_empty() {
        append_pieces(output, rest);
        return;
    }
    while let (Some(left), Some(right)) = (last_character(output), first_character(&rest)) {
        match meet(left, right) {
            Meeting::Keep => break,
            Meeting::DropRight => remove_first(&mut rest, left),
            Meeting::DropLeft => remove_last(output),
        }
    }
    output.extend(links);
    output.extend(rest);
}

/// Drop the punctuation at the start of a text that gives way to a character
/// before it.
pub(super) fn meet_across(left: Option<char>, next: &mut Vec<Inline>) {
    if let (Some(left), Some(right)) = (left, first_character(next))
        && matches!(meet(left, right), Meeting::DropRight)
    {
        remove_first(next, left);
    }
}

enum Meeting {
    Keep,
    DropLeft,
    DropRight,
}

fn meet(left: char, right: char) -> Meeting {
    match (left, right) {
        (',', ',')
        | ('.', '.')
        | ('?', '.' | '?' | ':')
        | ('!', '.' | '!' | ':')
        | (';', '.' | ';' | ':')
        | (':', '.' | ':') => Meeting::DropRight,
        (';' | ':', '?' | '!') | (' ', ' ' | '.' | ',') => Meeting::DropLeft,
        _ => Meeting::Keep,
    }
}

pub(super) fn children(inline: &Inline) -> Option<&Vec<Inline>> {
    match inline {
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Link(_, children, _)
        | Inline::Span(_, children) => Some(children),
        _ => None,
    }
}

fn children_mut(inline: &mut Inline) -> Option<&mut Vec<Inline>> {
    match inline {
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Link(_, children, _)
        | Inline::Span(_, children) => Some(children),
        _ => None,
    }
}

/// Where the text of a span ends, before the closing mark if it is a
/// quotation from [`mark_quotations`].
fn text_end(attr: &Attr, children: &[Inline]) -> usize {
    let is_mark = |inline: &Inline| {
        matches!(inline, Inline::Str(mark)
            if !mark.is_empty() && mark.chars().all(|c| c.is_whitespace() || "\"'“”„‚‘’«»‹›「」『』".contains(c)))
    };
    match children {
        [open, .., close] if *attr == Attr::empty() && is_mark(open) && is_mark(close) => {
            children.len() - 1
        }
        _ => children.len(),
    }
}

/// Whether an inline is a link without content.
fn is_empty_link(inline: &Inline) -> bool {
    matches!(inline, Inline::Link(_, children, _) if children.is_empty())
}

pub(super) fn last_character(inlines: &[Inline]) -> Option<char> {
    match inlines.last()? {
        Inline::Str(text) => text.chars().next_back(),
        Inline::Space | Inline::SoftBreak => Some(' '),
        // Punctuation also meets across a closing quotation mark.
        Inline::Quoted(_, children) => last_character(children),
        Inline::Span(attr, children) => last_character(&children[..text_end(attr, children)]),
        inline => last_character(children(inline)?),
    }
}

pub(super) fn first_character(inlines: &[Inline]) -> Option<char> {
    match inlines.first()? {
        Inline::Str(text) => text.chars().next(),
        Inline::Space | Inline::SoftBreak => Some(' '),
        inline => first_character(children(inline)?),
    }
}

/// Remove the first character and those directly after it that also give way
/// to the character on the left. Markup that becomes empty stays.
fn remove_first(inlines: &mut Vec<Inline>, left: char) {
    if inlines
        .first_mut()
        .is_some_and(|first| trim_first(first, left))
    {
        inlines.remove(0);
    }
}

/// Trim a single inline that meets the left character, and say if it is gone.
fn trim_first(inline: &mut Inline, left: char) -> bool {
    match inline {
        Inline::Str(text) => {
            let end = text
                .find(|right| !matches!(meet(left, right), Meeting::DropRight))
                .unwrap_or(text.len());
            text.drain(..end);
            text.is_empty()
        }
        Inline::Space | Inline::SoftBreak => true,
        inline => {
            if let Some(children) = children_mut(inline) {
                remove_first(children, left);
            }
            false
        }
    }
}

/// Drop the punctuation that a footnote would start with, and one space.
pub(super) fn drop_leading_marks(inlines: &mut Vec<Inline>) {
    let mut index = 0;
    while let Some(inline) = inlines.get_mut(index) {
        match inline {
            Inline::Str(text) if !text.is_empty() => {
                let marks = text
                    .find(|c| !matches!(c, ',' | '.' | ';' | ':'))
                    .unwrap_or(text.len());
                let space = usize::from(text[marks..].starts_with(' '));
                let end = marks + space;
                if end < text.len() {
                    text.drain(..end);
                    break;
                }
                inlines.remove(index);
                if space != 0 {
                    break;
                }
            }
            Inline::Space | Inline::SoftBreak => {
                inlines.remove(index);
                break;
            }
            inline if is_empty_link(inline) => index += 1,
            inline => {
                if let Some(children) = children_mut(inline) {
                    drop_leading_marks(children);
                }
                break;
            }
        }
    }
}

pub(super) fn remove_last(inlines: &mut Vec<Inline>) {
    match inlines.last_mut() {
        Some(Inline::Str(text)) => {
            text.pop();
            if text.is_empty() {
                inlines.pop();
            }
        }
        Some(Inline::Space | Inline::SoftBreak) => {
            inlines.pop();
        }
        Some(Inline::Quoted(_, children)) => remove_last(children),
        Some(Inline::Span(attr, children)) => {
            let marks = children.split_off(text_end(attr, children));
            remove_last(children);
            children.extend(marks);
        }
        Some(inline) => {
            if let Some(children) = children_mut(inline) {
                remove_last(children);
            }
        }
        None => {}
    }
}

/// Text without the marks that formatted quotations would get.
pub(super) fn text_without_marks(inlines: &[Inline]) -> String {
    let mut text = String::new();
    for inline in inlines {
        match inline {
            Inline::Quoted(_, children) => text.push_str(&text_without_marks(children)),
            other => match children(other) {
                Some(inner) => text.push_str(&text_without_marks(inner)),
                None => {
                    text.push_str(&crate::layout::blocks::stringify(std::slice::from_ref(
                        other,
                    )));
                }
            },
        }
    }
    text
}

/// Turn quotations into the locale's quotation marks. Quotations inside
/// others take the inner marks, all of them where `inside` is set.
pub(super) fn mark_quotations(
    inlines: Vec<Inline>,
    locales: &Locales,
    inside: bool,
    budget: &Budget,
) -> Vec<Inline> {
    mark_quotes(inlines, &locales.quotes(), inside, budget)
}

fn mark_quotes(
    inlines: Vec<Inline>,
    marks: &[&str; 4],
    inside: bool,
    budget: &Budget,
) -> Vec<Inline> {
    let mut output = Vec::with_capacity(inlines.len());
    for mut inline in inlines {
        if let Inline::Quoted(_, children) = inline {
            let (open, close) = if inside {
                (marks[2], marks[3])
            } else {
                (marks[0], marks[1])
            };
            if !budget.copy(open.len() + close.len()) {
                return Vec::new();
            }
            let mut quoted = vec![Inline::Str(open.to_owned())];
            quoted.extend(mark_quotes(children, marks, !inside, budget));
            quoted.push(Inline::Str(close.to_owned()));
            output.push(Inline::Span(Attr::empty(), quoted));
            continue;
        }
        if let Some(children) = children_mut(&mut inline) {
            *children = mark_quotes(std::mem::take(children), marks, inside, budget);
        }
        output.push(inline);
    }
    output
}

/// Whether an inline is a quotation that has its marks already.
fn is_marked_quotation(inline: &Inline, closing: &[&str]) -> bool {
    matches!(
        inline,
        Inline::Span(attr, children)
            if *attr == Attr::empty()
                && children.len() > 1
                && matches!(children.last(), Some(Inline::Str(mark)) if closing.contains(&mark.as_str()))
    )
}

/// The content of the quotation that ends an inline with one of these closing
/// marks, and where in it the mark stands.
pub(super) fn closing_quotation<'a>(
    inline: &'a mut Inline,
    closing: &[&str],
) -> Option<(&'a mut Vec<Inline>, usize)> {
    let marked = is_marked_quotation(inline, closing);
    let quoted = matches!(&*inline, Inline::Quoted(..));
    let children = match inline {
        Inline::Quoted(_, children) => children,
        inline => children_mut(inline)?,
    };
    if quoted || marked {
        let end = children.len() - usize::from(marked);
        return Some((children, end));
    }
    closing_quotation(children.last_mut()?, closing)
}

/// Where the locale wants it, move a full stop or comma after a quotation
/// inside it.
pub(super) fn move_punctuation(inlines: &mut Vec<Inline>, locales: &Locales) {
    if locales.punctuation_in_quote() {
        let [_, close, _, close_inner] = locales.quotes();
        move_inside(inlines, &[close, close_inner], false);
    }
}

fn move_inside(inlines: &mut Vec<Inline>, closing: &[&str], quoted: bool) {
    for inline in inlines.iter_mut() {
        let quoted = quoted || is_marked_quotation(inline, closing);
        match inline {
            Inline::Quoted(_, children) => move_inside(children, closing, true),
            inline => {
                if let Some(children) = children_mut(inline) {
                    move_inside(children, closing, quoted);
                }
            }
        }
    }
    let mut output: Vec<Inline> = Vec::with_capacity(inlines.len());
    for mut inline in inlines.drain(..) {
        if let Inline::Str(text) = &mut inline
            && text.starts_with(['.', ','])
            && let Some(quotation) = output.last_mut()
            && let Some((children, end)) = closing_quotation(quotation, closing)
        {
            let mut end = end;
            // Another mark behind the one that moves meets it there, but not
            // inside of other quotation marks.
            for _ in 0..if quoted { 1 } else { 2 } {
                if !text.starts_with(['.', ',']) {
                    break;
                }
                let mark = text.remove(0);
                if !ends_with_stop(&children[..end], closing) {
                    children.insert(end, Inline::Str(mark.to_string()));
                    end += 1;
                }
            }
            if text.is_empty() {
                continue;
            }
        }
        output.push(inline);
    }
    *inlines = output;
}

fn ends_with_stop(inlines: &[Inline], closing: &[&str]) -> bool {
    match inlines.last() {
        Some(Inline::Quoted(_, children)) => ends_with_stop(children, closing),
        Some(Inline::Str(text)) => text.ends_with(['.', ',', '?', '!']),
        Some(inline) => children(inline).is_some_and(|children| {
            // A closing mark hides no stop before it.
            let end = children.len() - usize::from(is_marked_quotation(inline, closing));
            ends_with_stop(&children[..end], closing)
        }),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joining_citation_pieces_does_not_merge_across_a_break_after_trimming() {
        let text = |text: &str| Inline::Str(text.into());
        let mut left = vec![text("Vol.")];
        append_pieces(&mut left, vec![text("."), text("Harbor")]);
        assert_eq!(left, [text("Vol."), text("Harbor")]);

        let mut left = vec![text("Harbor"), text(" ")];
        append_pieces(&mut left, vec![text(", 2001")]);
        assert_eq!(left, [text("Harbor"), text(", 2001")]);
    }

    #[test]
    fn a_part_that_gives_way_keeps_those_around_it_apart() {
        let text = |text: &str| vec![Inline::Str(text.into())];
        let blank = || link("#ref-a", Vec::new());
        let comma = || text(",");
        assert_eq!(
            meet_in_turn(vec![text("Aa"), comma(), comma()]),
            text("Aa,")
        );
        let three = vec![comma(), comma(), comma()];
        assert_eq!(meet_in_turn(three), text(",,"));
        let linked = || vec![Inline::Str(",".into()), blank()];
        assert_eq!(
            meet_in_turn(vec![linked(), linked(), linked()]),
            [linked(), vec![blank()], linked()].concat()
        );
    }

    #[test]
    fn punctuation_meets_beyond_several_links() {
        let blank = || link("#ref-a", Vec::new());
        let space = || Inline::Space;
        let mut output = vec![
            Inline::Str("Aa,".into()),
            space(),
            blank(),
            space(),
            blank(),
        ];
        append_across_links(&mut output, vec![Inline::Str(",".into())]);
        assert_eq!(output, [Inline::Str("Aa,".into()), blank(), blank()]);
    }

    #[test]
    fn note_prefix_trimming_preserves_markup_and_drops_only_one_space() {
        let text = |text: &str| Inline::Str(text.into());
        let mut body = vec![
            text(".,"),
            text(";;"),
            Inline::Emph(vec![text(":"), text(".,  Épilogue")]),
            text("!"),
        ];
        drop_leading_marks(&mut body);
        assert_eq!(body, [Inline::Emph(vec![text(" Épilogue")]), text("!")]);

        let mut body = vec![text("."), Inline::SoftBreak, text(". Next")];
        drop_leading_marks(&mut body);
        assert_eq!(body, [text(". Next")]);
    }
}
