//! CSL JSON rich-text markup, as Pandoc 3.14 reads it into inlines.
//!
//! CSL JSON string fields may carry a small HTML-like vocabulary (`<i>`, `<b>`,
//! `<u>`, `<sup>`, `<sub>`, `<sc>`, small-caps / `nocase` / `nodecor` spans)
//! plus straight and curly quotes. The grammar is an ordered choice with
//! backtracking: an opener that never meets its closer is read as literal
//! text. Results are computed right to left so every position is parsed once
//! and deep or unclosed nesting cannot exhaust the stack or take exponential
//! time.

use folio_core::model::{Attr, Inline, QuoteType};

/// Successfully closed markup nested deeper than this is rejected rather than
/// building an inline tree too deep to serialize safely.
pub(super) const MAX_NESTING: usize = 256;

#[derive(Debug)]
pub(super) struct TooDeep;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Wrapper {
    Quoted,
    Emph,
    Strong,
    Underline,
    NoDecoration,
    SmallCaps,
    Superscript,
    Subscript,
    NoCase,
}

/// Tag constructs in the reference's order of preference.
const TAGS: [(&str, &str, Wrapper); 9] = [
    ("<i>", "</i>", Wrapper::Emph),
    ("<b>", "</b>", Wrapper::Strong),
    ("<u>", "</u>", Wrapper::Underline),
    ("<span class=\"nodecor\">", "</span>", Wrapper::NoDecoration),
    (
        "<span style=\"font-variant:small-caps;\">",
        "</span>",
        Wrapper::SmallCaps,
    ),
    ("<sc>", "</sc>", Wrapper::SmallCaps),
    ("<sup>", "</sup>", Wrapper::Superscript),
    ("<sub>", "</sub>", Wrapper::Subscript),
    ("<span class=\"nocase\">", "</span>", Wrapper::NoCase),
];

/// Quote openers and their only accepted closer.
const QUOTES: [(char, char); 4] = [('"', '"'), ('\'', '\''), ('“', '”'), ('‘', '’')];

/// Every closer that a construct may wait for; indexes into the scan tables.
const CLOSERS: [&str; 11] = [
    "\"", "'", "”", "’", "</i>", "</b>", "</u>", "</span>", "</sc>", "</sup>", "</sub>",
];

fn closer_index(closer: &str) -> usize {
    CLOSERS
        .iter()
        .position(|candidate| *candidate == closer)
        .expect("every construct closer is tabulated")
}

#[derive(Clone, Copy, Debug)]
enum Element {
    /// The characters up to the next element.
    Text,
    Wrapped {
        wrapper: Wrapper,
        content_start: usize,
        content_end: usize,
    },
}

fn is_special(c: char) -> bool {
    matches!(c, '<' | '>' | '\'' | '"' | '’' | '‘' | '“' | '”')
}

/// Whether text can mean anything but itself. Without these characters,
/// [`inlines`] only splits it at spaces and narrows some of them.
pub(super) fn has_markup(text: &str) -> bool {
    text.contains(is_special)
}

/// Haskell's `isAlphaNum`: letters and numbers.
fn is_alpha_num(c: char) -> bool {
    c.is_alphabetic() || c.is_numeric()
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '’'
}

fn is_quote_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

pub(super) fn add_narrow_space(text: String) -> String {
    if !text.contains(' ') || !text.contains(['«', '»', '!', '?', ';']) {
        return text;
    }
    text.replace("« ", "«\u{202f}")
        .replace(" »", "\u{202f}»")
        .replace(" !", "\u{202f}!")
        .replace(" ?", "\u{202f}?")
        .replace(" ;", "\u{202f};")
}

struct Parser<'a> {
    chars: &'a [char],
    /// Where the run of letters and numbers, or of other characters without
    /// a meaning, ends that starts at each position.
    run_ends: Vec<usize>,
    /// Parsed element starting at each position and the position after it.
    elements: Vec<Option<(Element, usize)>>,
    /// For each closer, the first position on the element chain starting at
    /// a position where that closer matches.
    closer_hits: Vec<Vec<Option<usize>>>,
}

impl<'a> Parser<'a> {
    fn new(chars: &'a [char]) -> Self {
        let len = chars.len();
        let mut parser = Self {
            chars,
            run_ends: vec![len; len],
            elements: vec![None; len],
            closer_hits: vec![vec![None; len + 1]; CLOSERS.len()],
        };
        for position in (0..len).rev() {
            let same = chars.get(position + 1).is_some_and(|next| {
                !is_special(*next)
                    && !is_special(chars[position])
                    && is_alpha_num(*next) == is_alpha_num(chars[position])
            });
            parser.run_ends[position] = if same {
                parser.run_ends[position + 1]
            } else {
                position + 1
            };
            let (element, end) = parser.element_at(position);
            for (closer, text) in CLOSERS.iter().enumerate() {
                parser.closer_hits[closer][position] = if parser.starts_with(position, text) {
                    Some(position)
                } else {
                    parser.closer_hits[closer][end]
                };
            }
            parser.elements[position] = Some((element, end));
        }
        parser
    }

    fn starts_with(&self, position: usize, text: &str) -> bool {
        for (index, expected) in (position..).zip(text.chars()) {
            if self.chars.get(index) != Some(&expected) {
                return false;
            }
        }
        true
    }

    fn element_at(&self, position: usize) -> (Element, usize) {
        let chars = self.chars;
        let first = chars[position];
        if !is_special(first) {
            let end = self.run_ends[position];
            let has_tail = is_alpha_num(first)
                && chars.get(end).is_some_and(|next| is_apostrophe(*next))
                && chars.get(end + 1).is_some_and(|next| is_alpha_num(*next));
            let end = if has_tail {
                self.run_ends[end + 1]
            } else {
                end
            };
            return (Element::Text, end);
        }
        for (open, close) in QUOTES {
            if first != open {
                continue;
            }
            let Some(&next) = chars.get(position + 1) else {
                continue;
            };
            if is_quote_space(next) || next == close {
                continue;
            }
            let mut closer_buffer = [0; 4];
            let closer = close.encode_utf8(&mut closer_buffer);
            if let Some(element) = self.wrapped(position + 1, closer, Wrapper::Quoted) {
                return element;
            }
        }
        for (open, close, wrapper) in TAGS {
            if self.starts_with(position, open) {
                if let Some(element) = self.wrapped(position + open.chars().count(), close, wrapper)
                {
                    return element;
                }
            }
        }
        (Element::Text, position + 1)
    }

    /// The text of an element without markup.
    fn text(&self, start: usize, end: usize) -> String {
        let characters = self.chars[start..end].iter();
        let text = characters.map(|c| if *c == '\'' { '’' } else { *c });
        add_narrow_space(text.collect())
    }

    fn wrapped(
        &self,
        content_start: usize,
        closer: &str,
        wrapper: Wrapper,
    ) -> Option<(Element, usize)> {
        let content_end = self.closer_hits[closer_index(closer)][content_start]?;
        Some((
            Element::Wrapped {
                wrapper,
                content_start,
                content_end,
            },
            content_end + closer.chars().count(),
        ))
    }

    fn element(&self, position: usize) -> (Element, usize) {
        self.elements[position].expect("every position before the end has a parsed element")
    }
}

struct Frame {
    wrapper: Option<Wrapper>,
    inlines: Vec<Inline>,
    position: usize,
    end: usize,
}

/// Read a CSL JSON rich-text string into inlines the way the reference does.
pub(super) fn inlines(text: &str) -> Result<Vec<Inline>, TooDeep> {
    let chars: Vec<char> = text.chars().collect();
    let parser = Parser::new(&chars);
    let mut stack = vec![Frame {
        wrapper: None,
        inlines: Vec::new(),
        position: 0,
        end: chars.len(),
    }];
    loop {
        let frame = stack
            .last_mut()
            .expect("the root frame is never popped early");
        if frame.position >= frame.end {
            let finished = stack.pop().expect("a frame is on the stack");
            let Some(wrapper) = finished.wrapper else {
                return Ok(finished.inlines);
            };
            let inline = wrap(wrapper, finished.inlines);
            let parent = stack.last_mut().expect("wrapped frames have a parent");
            push_inline(&mut parent.inlines, inline);
            continue;
        }
        let start = frame.position;
        let (element, next) = parser.element(start);
        frame.position = next;
        match element {
            Element::Text => {
                for inline in text_inlines(&parser.text(start, next)) {
                    push_inline(&mut frame.inlines, inline);
                }
            }
            Element::Wrapped {
                wrapper,
                content_start,
                content_end,
            } => {
                if stack.len() > MAX_NESTING {
                    return Err(TooDeep);
                }
                stack.push(Frame {
                    wrapper: Some(wrapper),
                    inlines: Vec::new(),
                    position: content_start,
                    end: content_end,
                });
            }
        }
    }
}

fn wrap(wrapper: Wrapper, inlines: Vec<Inline>) -> Inline {
    let span = |class: &str, inlines| {
        Inline::Span(
            Attr {
                classes: vec![class.to_owned()],
                ..Attr::empty()
            },
            inlines,
        )
    };
    match wrapper {
        Wrapper::Quoted => Inline::Quoted(QuoteType::DoubleQuote, inlines),
        Wrapper::Emph => Inline::Emph(inlines),
        Wrapper::Strong => Inline::Strong(inlines),
        Wrapper::Underline => Inline::Underline(inlines),
        Wrapper::NoDecoration => span("nodecoration", inlines),
        Wrapper::SmallCaps => Inline::SmallCaps(inlines),
        Wrapper::Superscript => Inline::Superscript(inlines),
        Wrapper::Subscript => Inline::Subscript(inlines),
        Wrapper::NoCase => span("nocase", inlines),
    }
}

/// Pandoc's `Builder.text`: runs of space, tab, CR and LF become `Space`, or
/// `SoftBreak` when the run contains a line ending; everything else is `Str`.
pub(crate) fn text_inlines(text: &str) -> Vec<Inline> {
    let is_space = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    let mut inlines = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let space = is_space(first);
        let end = rest
            .find(|c: char| is_space(c) != space)
            .unwrap_or(rest.len());
        let (run, tail) = rest.split_at(end);
        inlines.push(if !space {
            Inline::Str(run.to_owned())
        } else if run.contains(['\r', '\n']) {
            Inline::SoftBreak
        } else {
            Inline::Space
        });
        rest = tail;
    }
    inlines
}

/// Whether [`push_inline`] could merge two neighbours.
pub(super) fn may_merge(left: &Inline, right: &Inline) -> bool {
    let is_space = |inline: &Inline| {
        matches!(
            inline,
            Inline::Space | Inline::SoftBreak | Inline::LineBreak
        )
    };
    std::mem::discriminant(left) == std::mem::discriminant(right)
        || (is_space(left) && is_space(right))
}

/// Append one inline with the boundary merging of Pandoc's `Inlines` monoid.
pub(crate) fn push_inline(inlines: &mut Vec<Inline>, inline: Inline) {
    let Some(last) = inlines.pop() else {
        inlines.push(inline);
        return;
    };
    let merged = match (last, inline) {
        (Inline::Space, Inline::Space) => Ok(Inline::Space),
        (Inline::Space, Inline::SoftBreak)
        | (Inline::SoftBreak, Inline::Space)
        | (Inline::SoftBreak, Inline::SoftBreak) => Ok(Inline::SoftBreak),
        (Inline::Space | Inline::SoftBreak, Inline::LineBreak)
        | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => Ok(Inline::LineBreak),
        (Inline::Str(mut left), Inline::Str(right)) => {
            left.push_str(&right);
            Ok(Inline::Str(left))
        }
        (Inline::Emph(mut left), Inline::Emph(right)) => {
            left.extend(right);
            Ok(Inline::Emph(left))
        }
        (Inline::Underline(mut left), Inline::Underline(right)) => {
            left.extend(right);
            Ok(Inline::Underline(left))
        }
        (Inline::Strong(mut left), Inline::Strong(right)) => {
            left.extend(right);
            Ok(Inline::Strong(left))
        }
        (Inline::Subscript(mut left), Inline::Subscript(right)) => {
            left.extend(right);
            Ok(Inline::Subscript(left))
        }
        (Inline::Superscript(mut left), Inline::Superscript(right)) => {
            left.extend(right);
            Ok(Inline::Superscript(left))
        }
        (Inline::Strikeout(mut left), Inline::Strikeout(right)) => {
            left.extend(right);
            Ok(Inline::Strikeout(left))
        }
        (last, inline) => Err((last, inline)),
    };
    match merged {
        Ok(inline) => inlines.push(inline),
        Err((last, inline)) => {
            inlines.push(last);
            inlines.push(inline);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(inlines: &[Inline]) -> String {
        inlines
            .iter()
            .map(|inline| match inline {
                Inline::Str(text) => format!("{text:?}"),
                Inline::Space => "Sp".into(),
                Inline::SoftBreak => "SB".into(),
                Inline::Quoted(_, children) => format!("Q[{}]", show(children)),
                Inline::Emph(children) => format!("Emph[{}]", show(children)),
                Inline::Strong(children) => format!("Strong[{}]", show(children)),
                Inline::Span(attr, children) => {
                    format!("Span{:?}[{}]", attr.classes, show(children))
                }
                other => format!("{other:?}"),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn read(text: &str) -> String {
        show(&inlines(text).unwrap())
    }

    #[test]
    fn quotes_and_apostrophes_follow_the_reference_grammar() {
        assert_eq!(
            read("It's a dog's life"),
            r#""It’s" Sp "a" Sp "dog’s" Sp "life""#
        );
        assert_eq!(read("rock 'n' roll"), r#""rock" Sp Q["n"] Sp "roll""#);
        assert_eq!(read("\"a \"b\" c\""), r#"Q["a" Sp] "b\"" Sp "c\"""#);
        assert_eq!(read("''a''"), r#""’" Q["a"] "’""#);
        assert_eq!(read("‘‘a’’"), r#"Q[Q["a"]]"#);
        assert_eq!(read("“ a”"), r#""“" Sp "a”""#);
        assert_eq!(read("'unclosed"), r#""’unclosed""#);
    }

    #[test]
    fn tags_backtrack_to_literal_text_when_unclosed() {
        assert_eq!(read("<i>unclosed"), r#""<i>unclosed""#);
        assert_eq!(read("<i>\"a</i>\""), r#""<i>" Q["a</i>"]"#);
        assert_eq!(read("\"<i>a\"</i>"), r#""\"" Emph["a\""]"#);
        assert_eq!(read("<i>a</i><i>b</i>"), r#"Emph["a" "b"]"#);
        assert_eq!(
            read("<span class=\"nocase\">NC</span>"),
            r#"Span["nocase"]["NC"]"#
        );
    }

    #[test]
    fn narrow_spaces_and_breaks_match_the_reference() {
        assert_eq!(read("a « b » c"), r#""a" Sp "«\u{202f}b\u{202f}»" Sp "c""#);
        assert_eq!(read("a\n\nb\tc"), r#""a" SB "b" Sp "c""#);
        assert_eq!(read(" lead "), r#"Sp "lead" Sp"#);
    }

    #[test]
    fn text_without_markup_needs_no_parser() {
        for text in [
            "",
            " ",
            ", ",
            "« a » b ! c ? d ; e: f.  g\n h\t\ti",
            "« » !x ; ;",
            "é—1½ ٣\u{301} & co. (a b) \r\n [z]",
        ] {
            assert!(!has_markup(text));
            let direct = text_inlines(&add_narrow_space(text.to_owned()));
            assert_eq!(direct, inlines(text).unwrap(), "{text:?}");
        }
        for text in ["it's", "<i>a</i>", "“a”"] {
            assert!(has_markup(text));
        }
    }

    #[test]
    fn long_words_are_read_once() {
        // Keeping the rest of the word for every character would take
        // hundreds of gigabytes.
        let word = "x".repeat(1_000_000);
        let text = format!("<i>{word}</i>'{word}");
        let read = inlines(&text).unwrap();
        assert_eq!(
            read,
            [
                Inline::Emph(vec![Inline::Str(word.clone())]),
                Inline::Str(format!("’{word}"))
            ]
        );
    }

    #[test]
    fn pathological_input_is_linear_and_deep_nesting_is_rejected() {
        let unclosed = "<i><b>“<sup>".repeat(20_000);
        assert_eq!(
            inlines(&unclosed).unwrap(),
            vec![Inline::Str(unclosed.clone())]
        );
        let deep = format!(
            "{}x{}",
            "<b>".repeat(MAX_NESTING + 1),
            "</b>".repeat(MAX_NESTING + 1)
        );
        assert!(inlines(&deep).is_err());
        let shallow = format!("{}x{}", "<b>".repeat(8), "</b>".repeat(8));
        assert!(inlines(&shallow).is_ok());
    }
}
