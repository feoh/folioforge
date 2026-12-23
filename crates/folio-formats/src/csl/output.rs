//! Rendered citation text: joining with CSL's punctuation rules, formatting
//! and quotation marks.

use super::locale::Locales;
use super::markup::push_inline;
use super::style::{Display, Format, Vertical};
use folio_core::model::{Attr, Inline};

/// A part of the output that later steps have to find again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Tag {
    /// The output of a `cs:names` element, with whatever substituted it.
    Names,
    /// One name inside a `cs:names` element.
    Name,
    /// The year or date that a year suffix belongs to.
    Year,
    YearSuffix,
    CitationNumber,
    Title,
    Locator,
}

#[derive(Clone, Debug, Default)]
pub(super) enum Node {
    #[default]
    Empty,
    Text(Vec<Inline>),
    /// Children joined by a delimiter.
    Join(String, Vec<Node>),
    Format(Box<Format>, Box<Node>),
    Tagged(Tag, Box<Node>),
    Link(String, Box<Node>),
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

    pub(super) fn formatted(self, format: &Format) -> Self {
        if self.is_empty() {
            return Self::Empty;
        }
        match self.only_link() {
            // An address that the affixes complete is linked with them.
            Some(url) if format!("{}{}", format.prefix, self.plain()).eq_ignore_ascii_case(url) => {
                let url = url.to_owned();
                let inner = Self::Format(Box::new(format.clone()), Box::new(self.without_links()));
                Self::Link(url, Box::new(inner))
            }
            _ => Self::Format(Box::new(format.clone()), Box::new(self)),
        }
    }

    pub(super) fn plain(&self) -> String {
        crate::layout::blocks::stringify(&self.render())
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
            Self::Join(_, children) => children.iter().all(Self::is_empty),
            Self::Format(_, child)
            | Self::Tagged(_, child)
            | Self::Link(_, child)
            | Self::NoCase(child) => child.is_empty(),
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
            | Self::NoCase(child) => child.find(tag),
            Self::Empty | Self::Text(_) => None,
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
            | Self::NoCase(child) => child.find_mut(tag),
            Self::Empty | Self::Text(_) => None,
        }
    }

    /// The names that the output starts with.
    pub(super) fn leading_names(&self) -> Option<&Self> {
        match self {
            Self::Tagged(Tag::Names, _) => Some(self),
            Self::Join(_, children) => children
                .iter()
                .find(|child| !child.is_empty())?
                .leading_names(),
            Self::Format(_, child) | Self::Tagged(_, child) | Self::Link(_, child) => {
                child.leading_names()
            }
            Self::Empty | Self::Text(_) | Self::NoCase(_) => None,
        }
    }

    pub(super) fn take_leading_names(&mut self) -> Option<Self> {
        self.leading_names()?;
        self.take(Tag::Names)
    }

    /// Take the first part with a tag out of the output.
    pub(super) fn take(&mut self, tag: Tag) -> Option<Self> {
        self.find_mut(tag).map(std::mem::take)
    }

    pub(super) fn render(&self) -> Vec<Inline> {
        match self {
            Self::Empty => Vec::new(),
            Self::Text(inlines) => inlines.clone(),
            Self::Join(delimiter, children) => {
                let delimiter = style_text(delimiter);
                let mut output = Vec::new();
                for child in children {
                    let child = child.render();
                    if child.is_empty() {
                        continue;
                    }
                    let separated = matches!(first_character(&child), Some(',' | ';' | '.'));
                    if !output.is_empty() && !separated {
                        append(&mut output, delimiter.clone());
                    }
                    append(&mut output, child);
                }
                output
            }
            Self::Format(format, child) => apply_format(format, child.render()),
            Self::Tagged(_, child) => child.render(),
            Self::NoCase(child) => vec![span("nocase", child.render())],
            Self::Link(url, child) => {
                let children = child.render();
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
    let mut output = style_text(&format.prefix);
    append(&mut output, content);
    append(&mut output, style_text(&format.suffix));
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

/// Formatting without quotation marks, affixes and display.
pub(super) fn decorated(format: &Format, mut content: Vec<Inline>) -> Vec<Inline> {
    if format.italic == Some(true) {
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
    while let (Some(left), Some(right)) = (last_character(output), first_character(&next)) {
        match meet(left, right) {
            Meeting::Keep => break,
            Meeting::DropRight => remove_first(&mut next),
            Meeting::DropLeft => remove_last(output),
        }
    }
    for inline in next {
        push_inline(output, inline);
    }
}

enum Meeting {
    Keep,
    DropLeft,
    DropRight,
}

fn meet(left: char, right: char) -> Meeting {
    match (left, right) {
        (' ', ' ')
        | (',', ',')
        | ('.', '.')
        | ('?', '.' | '?' | ':')
        | ('!', '.' | '!' | ':')
        | (';', '.' | ';' | ':')
        | (':', '.' | ':') => Meeting::DropRight,
        (';' | ':', '?' | '!') | (' ', '.' | ',') => Meeting::DropLeft,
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

pub(super) fn last_character(inlines: &[Inline]) -> Option<char> {
    match inlines.last()? {
        Inline::Str(text) => text.chars().next_back(),
        Inline::Space | Inline::SoftBreak => Some(' '),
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

/// Remove the first character. Markup that becomes empty stays.
fn remove_first(inlines: &mut Vec<Inline>) {
    match inlines.first_mut() {
        Some(Inline::Str(text)) => {
            let mut characters = text.chars();
            characters.next();
            *text = characters.as_str().to_owned();
            if text.is_empty() {
                inlines.remove(0);
            }
        }
        Some(Inline::Space | Inline::SoftBreak) => {
            inlines.remove(0);
        }
        Some(inline) => {
            if let Some(children) = children_mut(inline) {
                remove_first(children);
            }
        }
        None => {}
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
        Some(inline) => {
            if let Some(children) = children_mut(inline) {
                remove_last(children);
            }
        }
        None => {}
    }
}

/// Turn quotations into the locale's quotation marks. Quotations inside
/// others take the inner marks.
pub(super) fn mark_quotations(inlines: Vec<Inline>, locales: &Locales) -> Vec<Inline> {
    mark_quotes(inlines, &locales.quotes(), false)
}

fn mark_quotes(inlines: Vec<Inline>, marks: &[&str; 4], inside: bool) -> Vec<Inline> {
    let mut output = Vec::with_capacity(inlines.len());
    for mut inline in inlines {
        if let Inline::Quoted(_, children) = inline {
            let (open, close) = if inside {
                (marks[2], marks[3])
            } else {
                (marks[0], marks[1])
            };
            let mut quoted = vec![Inline::Str(open.to_owned())];
            quoted.extend(mark_quotes(children, marks, !inside));
            quoted.push(Inline::Str(close.to_owned()));
            output.push(Inline::Span(Attr::empty(), quoted));
            continue;
        }
        if let Some(children) = children_mut(&mut inline) {
            *children = mark_quotes(std::mem::take(children), marks, inside);
        }
        output.push(inline);
    }
    output
}

/// The content of the quotation that ends an inline, and where in it the
/// closing mark stands.
pub(super) fn closing_quotation<'a>(
    inline: &'a mut Inline,
    close: &str,
) -> Option<(&'a mut Vec<Inline>, usize)> {
    let marked = matches!(
        &*inline,
        Inline::Span(attr, children)
            if *attr == Attr::empty()
                && children.len() > 1
                && matches!(children.last(), Some(Inline::Str(mark)) if mark == close)
    );
    let quoted = matches!(&*inline, Inline::Quoted(..));
    let children = match inline {
        Inline::Quoted(_, children) => children,
        inline => children_mut(inline)?,
    };
    if quoted || marked {
        let end = children.len() - usize::from(marked);
        return Some((children, end));
    }
    closing_quotation(children.last_mut()?, close)
}

/// Where the locale wants it, move a full stop or comma after a quotation
/// inside it.
pub(super) fn move_punctuation(inlines: &mut Vec<Inline>, locales: &Locales) {
    if locales.punctuation_in_quote() {
        let [_, close, ..] = locales.quotes();
        move_inside(inlines, close);
    }
}

fn move_inside(inlines: &mut Vec<Inline>, close: &str) {
    for inline in inlines.iter_mut() {
        match inline {
            Inline::Quoted(_, children) => move_inside(children, close),
            inline => {
                if let Some(children) = children_mut(inline) {
                    move_inside(children, close);
                }
            }
        }
    }
    let mut index = 1;
    while index < inlines.len() {
        let (before, after) = inlines.split_at_mut(index);
        let moved = match (before.last_mut(), after.first_mut()) {
            (Some(quotation), Some(Inline::Str(text))) if text.starts_with(['.', ',']) => {
                match closing_quotation(quotation, close) {
                    Some((children, end)) => {
                        let mark = text.remove(0);
                        if !ends_with_stop(&children[..end]) {
                            children.insert(end, Inline::Str(mark.to_string()));
                        }
                        text.is_empty()
                    }
                    None => false,
                }
            }
            _ => false,
        };
        if moved {
            inlines.remove(index);
        } else {
            index += 1;
        }
    }
}

fn ends_with_stop(inlines: &[Inline]) -> bool {
    match inlines.last() {
        Some(Inline::Quoted(_, children)) => ends_with_stop(children),
        Some(Inline::Str(text)) => text.ends_with(['.', ',', '?', '!']),
        Some(inline) => children(inline).is_some_and(|children| ends_with_stop(children)),
        None => false,
    }
}
