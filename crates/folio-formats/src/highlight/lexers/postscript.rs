//! PostScript.
use super::TokenKind::{Comment, Float, Keyword, Normal, Number, String, Tag, Type};
use super::table::{Grammar, context, line_comment, rule, separate, words};

pub(super) static POSTSCRIPT: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("%!.*", Tag),
            rule("%", Comment).enter("line comment"),
            rule(r"/[^\s()\[\]{}/%]*", Type),
            // Parentheses inside a string do not count, nor does a backslash.
            rule(r"\(", String).enter("string"),
            words(Keyword, include_str!("words/postscript.txt")),
            separate(r"(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?", Float),
            separate(r"\d+", Number),
        ],
    ),
    context("string", String, &[rule(r"\)", String).leave()]),
    line_comment("line comment"),
])
.ignores_case();
