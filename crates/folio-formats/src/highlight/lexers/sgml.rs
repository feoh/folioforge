//! SGML.
use super::TokenKind::{Comment, Keyword, Normal, Tag, Type};
use super::table::{Go, Grammar, block_comment, context, rule};

pub(super) static SGML: Grammar = Grammar::new(&[
    context(
        "text",
        Normal,
        &[
            rule("<!--", Comment).enter("comment"),
            rule(r"<\s*/?\s*[A-Za-z_:][\w.:-]*", Keyword).enter("tag"),
        ],
    ),
    context(
        "tag",
        Tag,
        &[
            rule("/?>", Keyword).leave(),
            rule(r"\s*=\s*", Normal).enter("value"),
        ],
    ),
    context(
        "value",
        Type,
        &[
            rule("/?>", Keyword).go(Go::Leave(2)),
            rule("\"", Type).swap("string"),
        ],
    ),
    context("string", Type, &[rule("\"", Type).leave()]),
    block_comment("comment", &[rule("-->", Comment).leave()]),
]);
