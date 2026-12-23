//! The Haddock markup tree (`DocH`) and its `docAppend` normalization.
//!
//! Pandoc's Haddock reader converts haddock-library's `DocH` tree, and the
//! output depends on how that tree was assembled: adjacent strings merge,
//! adjacent lists of one kind merge, and a code block keeps inline pieces
//! separate. [`append`] reproduces `docAppend` exactly. A right-nested chain
//! `DocAppend a (DocAppend b c)` is stored as `Seq [a, b, c]` so long
//! documents do not build deep recursive structures.
use std::collections::VecDeque;

/// A `DocString` payload. Text produced by an out-of-range numeric character
/// reference is poisoned: the reference evaluates `chr` lazily and fails only
/// if the string reaches the output.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Text {
    pub(super) text: String,
    pub(super) bad_code_point: Option<i64>,
}

impl Text {
    pub(super) fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            bad_code_point: None,
        }
    }

    pub(super) fn push(&mut self, other: Text) {
        self.text.push_str(&other.text);
        self.bad_code_point = self.bad_code_point.or(other.bad_code_point);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Identifier {
    /// `v` or `t` namespace prefix.
    pub(super) namespace: Option<char>,
    pub(super) open: char,
    pub(super) name: String,
    pub(super) close: char,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Example {
    pub(super) expression: String,
    pub(super) result: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct GridTable {
    pub(super) header_rows: Vec<Vec<Doc>>,
    pub(super) body_rows: Vec<Vec<Doc>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Doc {
    Empty,
    /// Right-nested `DocAppend`: at least two items, the last never a `Seq`.
    Seq(VecDeque<Doc>),
    Str(Text),
    Paragraph(Box<Doc>),
    Identifier(Identifier),
    Module {
        name: String,
        label: Option<Box<Doc>>,
    },
    Emphasis(Box<Doc>),
    Monospaced(Box<Doc>),
    Bold(Box<Doc>),
    UnorderedList(Vec<Doc>),
    OrderedList(Vec<(i64, Doc)>),
    DefList(Vec<(Doc, Doc)>),
    CodeBlock(Box<Doc>),
    Hyperlink {
        url: String,
        label: Option<Box<Doc>>,
    },
    Pic {
        uri: String,
        title: Option<Text>,
    },
    MathInline(String),
    MathDisplay(String),
    AName(String),
    Property(String),
    Examples(Vec<Example>),
    Header {
        level: usize,
        title: Box<Doc>,
    },
    Table(GridTable),
}

impl Doc {
    pub(super) fn string(text: impl Into<String>) -> Self {
        Doc::Str(Text::new(text))
    }
}

/// haddock-library's `docAppend`.
pub(super) fn append(left: Doc, right: Doc) -> Doc {
    match (left, right) {
        (Doc::DefList(mut a), Doc::DefList(b)) => {
            a.extend(b);
            Doc::DefList(a)
        }
        (Doc::DefList(mut a), Doc::Seq(mut items))
            if matches!(items.front(), Some(Doc::DefList(_))) =>
        {
            if let Some(Doc::DefList(b)) = items.pop_front() {
                a.extend(b);
            }
            items.push_front(Doc::DefList(a));
            Doc::Seq(items)
        }
        (Doc::OrderedList(mut a), Doc::OrderedList(b)) => {
            a.extend(b);
            Doc::OrderedList(a)
        }
        (Doc::OrderedList(mut a), Doc::Seq(mut items))
            if matches!(items.front(), Some(Doc::OrderedList(_))) =>
        {
            if let Some(Doc::OrderedList(b)) = items.pop_front() {
                a.extend(b);
            }
            items.push_front(Doc::OrderedList(a));
            Doc::Seq(items)
        }
        (Doc::UnorderedList(mut a), Doc::UnorderedList(b)) => {
            a.extend(b);
            Doc::UnorderedList(a)
        }
        (Doc::UnorderedList(mut a), Doc::Seq(mut items))
            if matches!(items.front(), Some(Doc::UnorderedList(_))) =>
        {
            if let Some(Doc::UnorderedList(b)) = items.pop_front() {
                a.extend(b);
            }
            items.push_front(Doc::UnorderedList(a));
            Doc::Seq(items)
        }
        (Doc::Empty, doc) | (doc, Doc::Empty) => doc,
        (Doc::Str(mut a), Doc::Str(b)) => {
            a.push(b);
            Doc::Str(a)
        }
        // `DocAppend d (DocString s1) <> DocString s2`
        (Doc::Seq(mut items), Doc::Str(b))
            if items.len() == 2 && matches!(items.back(), Some(Doc::Str(_))) =>
        {
            if let Some(Doc::Str(a)) = items.back_mut() {
                a.push(b);
            }
            Doc::Seq(items)
        }
        // `DocString s1 <> DocAppend (DocString s2) d`
        (Doc::Str(mut a), Doc::Seq(mut items)) if matches!(items.front(), Some(Doc::Str(_))) => {
            if let Some(Doc::Str(b)) = items.pop_front() {
                a.push(b);
            }
            items.push_front(Doc::Str(a));
            Doc::Seq(items)
        }
        (left, Doc::Seq(mut items)) => {
            items.push_front(left);
            Doc::Seq(items)
        }
        (left, right) => Doc::Seq(VecDeque::from([left, right])),
    }
}

/// `docConcat = foldr docAppend DocEmpty`. Neighbouring strings are joined
/// first: appending each to all that follow it would copy a long paragraph
/// once per word.
pub(super) fn concat(docs: Vec<Doc>) -> Doc {
    let mut joined: Vec<Doc> = Vec::new();
    for doc in docs {
        match (joined.last_mut(), doc) {
            (_, Doc::Empty) => {}
            (Some(Doc::Str(text)), Doc::Str(next)) => text.push(next),
            (_, doc) => joined.push(doc),
        }
    }
    joined
        .into_iter()
        .rev()
        .fold(Doc::Empty, |rest, doc| append(doc, rest))
}

/// haddock-library's `docParagraph`: a paragraph that is only monospaced
/// text (with surrounding whitespace) becomes a code block.
pub(super) fn paragraph(doc: Doc) -> Doc {
    let is_blank = |doc: &Doc| match doc {
        Doc::Str(text) => text.bad_code_point.is_none() && text.text.chars().all(super::is_space),
        _ => false,
    };
    match doc {
        Doc::Monospaced(inner) => Doc::CodeBlock(Box::new(code_block(*inner))),
        Doc::Seq(mut items) => {
            let shape = items.len();
            let code = match shape {
                2 if is_blank(&items[0]) && matches!(items[1], Doc::Monospaced(_)) => Some(1),
                2 if matches!(items[0], Doc::Monospaced(_)) && is_blank(&items[1]) => Some(0),
                3 if is_blank(&items[0])
                    && matches!(items[1], Doc::Monospaced(_))
                    && is_blank(&items[2]) =>
                {
                    Some(1)
                }
                _ => None,
            };
            match code.and_then(|index| items.remove(index)) {
                Some(Doc::Monospaced(inner)) => Doc::CodeBlock(Box::new(code_block(*inner))),
                Some(other) => unreachable!("selected item is monospaced: {other:?}"),
                None => Doc::Paragraph(Box::new(Doc::Seq(items))),
            }
        }
        other => Doc::Paragraph(Box::new(other)),
    }
}

/// `docCodeBlock`: drop trailing spaces from the final string of a
/// paragraph-level monospaced block.
fn code_block(doc: Doc) -> Doc {
    match doc {
        Doc::Str(mut text) => {
            let kept = text.text.trim_end_matches(' ').len();
            text.text.truncate(kept);
            Doc::Str(text)
        }
        Doc::Seq(mut items) => {
            if let Some(last) = items.pop_back() {
                items.push_back(code_block(last));
            }
            Doc::Seq(items)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concat_is_a_right_fold_of_append() {
        let bad = |code| {
            Doc::Str(Text {
                text: "?".into(),
                bad_code_point: Some(code),
            })
        };
        let samples = [
            Doc::Empty,
            Doc::string("a"),
            Doc::string(""),
            bad(1),
            bad(2),
            Doc::Bold(Box::new(Doc::string("b"))),
            append(Doc::AName("n".into()), Doc::string(".")),
            Doc::UnorderedList(vec![Doc::string("i")]),
        ];
        let count = samples.len();
        for index in 0..count.pow(4) {
            let docs: Vec<Doc> = (0..4)
                .map(|place| samples[index / count.pow(place) % count].clone())
                .collect();
            let folded = docs
                .iter()
                .rev()
                .fold(Doc::Empty, |rest, doc| append(doc.clone(), rest));
            assert_eq!(concat(docs.clone()), folded, "{docs:?}");
        }
    }

    #[test]
    fn append_merges_strings_and_lists_like_doc_append() {
        assert_eq!(
            concat(vec![Doc::string("a"), Doc::string(" "), Doc::string("b")]),
            Doc::string("a b")
        );
        let link = Doc::Hyperlink {
            url: "u".into(),
            label: None,
        };
        // `DocAppend link "." <> DocAppend " x" emph` does not merge strings.
        let left = append(link.clone(), Doc::string("."));
        let right = append(Doc::string(" x"), Doc::Emphasis(Box::new(Doc::Empty)));
        let Doc::Seq(items) = append(left, right) else {
            panic!("expected a sequence");
        };
        assert_eq!(items.len(), 3);
        assert_eq!(items[1], Doc::string(" x"));
        assert_eq!(
            append(
                Doc::UnorderedList(vec![Doc::Empty]),
                append(Doc::UnorderedList(vec![Doc::Empty]), Doc::string("x"))
            ),
            Doc::Seq(VecDeque::from([
                Doc::UnorderedList(vec![Doc::Empty, Doc::Empty]),
                Doc::string("x")
            ]))
        );
    }

    #[test]
    fn monospaced_paragraph_becomes_code_block() {
        let mono = Doc::Monospaced(Box::new(Doc::string("a  ")));
        assert_eq!(
            paragraph(append(mono, Doc::string("  "))),
            Doc::CodeBlock(Box::new(Doc::string("a")))
        );
    }
}
