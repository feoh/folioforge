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

#[derive(Clone, Debug)]
enum Element {
    Text(String),
    Wrapped {
        wrapper: Wrapper,
        content_start: usize,
        content_end: usize,
    },
}

fn is_special(c: char) -> bool {
    matches!(c, '<' | '>' | '\'' | '"' | '’' | '‘' | '“' | '”')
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

fn add_narrow_space(text: String) -> String {
    if !text.contains(' ') {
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
            elements: vec![None; len],
            closer_hits: vec![vec![None; len + 1]; CLOSERS.len()],
        };
        for position in (0..len).rev() {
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
        let mut index = position;
        for expected in text.chars() {
            if self.chars.get(index) != Some(&expected) {
                return false;
            }
            index += 1;
        }
        true
    }

    fn element_at(&self, position: usize) -> (Element, usize) {
        let chars = self.chars;
        let first = chars[position];
        if is_alpha_num(first) && !is_special(first) {
            let mut end = position;
            while end < chars.len() && is_alpha_num(chars[end]) && !is_special(chars[end]) {
                end += 1;
            }
            let mut text: String = chars[position..end].iter().collect();
            if end + 1 < chars.len() && is_apostrophe(chars[end]) && is_alpha_num(chars[end + 1]) {
                let mut tail = end + 1;
                while tail < chars.len() && is_alpha_num(chars[tail]) {
                    tail += 1;
                }
                text.push('’');
                text.extend(&chars[end + 1..tail]);
                end = tail;
            }
            return (Element::Text(text), end);
        }
        if !is_alpha_num(first) && !is_special(first) {
            let mut end = position;
            while end < chars.len() && !is_alpha_num(chars[end]) && !is_special(chars[end]) {
                end += 1;
            }
            let text = chars[position..end].iter().collect();
            return (Element::Text(add_narrow_space(text)), end);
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
        let text = if first == '\'' {
            "’".to_owned()
        } else {
            first.to_string()
        };
        (Element::Text(text), position + 1)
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

    fn element(&self, position: usize) -> &(Element, usize) {
        self.elements[position]
            .as_ref()
            .expect("every position before the end has a parsed element")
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
        let (element, next) = parser.element(frame.position);
        frame.position = *next;
        match element {
            Element::Text(text) => {
                for inline in text_inlines(text) {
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
                    wrapper: Some(*wrapper),
                    inlines: Vec::new(),
                    position: *content_start,
                    end: *content_end,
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
pub(super) fn text_inlines(text: &str) -> Vec<Inline> {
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

/// Append one inline with the boundary merging of Pandoc's `Inlines` monoid.
pub(super) fn push_inline(inlines: &mut Vec<Inline>, inline: Inline) {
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
