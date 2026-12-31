//! The interface definition language of CORBA.
use super::TokenKind::{BaseN, Character, Comment, Keyword, Normal, Operator, String, Tag, Type};
use super::doxygen;
use super::table::{
    Go, Grammar, block_comment, context, embed, include, line_comment, remarks, rule, words,
};

pub(super) static IDL: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("^#if 0", Comment).enter("code that is off"),
            rule("^#", Tag).enter("directive"),
            include("comments"),
            words(
                Keyword,
                "FALSE Object TRUE any attribute case const context default enum exception fixed \
                 in inout interface module oneway out public raises readonly sequence struct \
                 switch typedef union unsigned",
            ),
            words(
                Type,
                "boolean char double float long octet short string void wchar wstring",
            ),
            rule("\"", String).enter("string"),
            rule(
                r#"'(?:\\(?:[abefnrtv"'?\\]|x[0-9a-fA-F]+|0[0-7]*)|[^'\\])'"#,
                Character,
            ),
            rule(r"\b0(?:[xX][0-9a-fA-F]+|[0-7]+)", BaseN),
            rule(r"[!%&()+,<=>?\[\]^{|}~-]", Operator),
        ],
    ),
    // A string goes on after the end of its line, but not in the line after a
    // backslash.
    context(
        "string",
        String,
        &[
            rule(r#"\\(?:[abefnrtv"'?\\]|x[0-9a-fA-F]+|0[0-7]*)"#, Character),
            rule(r"\\$", String)
                .enter("line after a backslash")
                .joins_lines(),
            rule("\"", String).leave(),
        ],
    ),
    context("line after a backslash", Normal, &[]).line_end(Go::Leave(1)),
    context(
        "comments",
        Normal,
        &[
            embed(doxygen::block_length, doxygen::whole),
            embed(doxygen::lines_length, doxygen::lines),
            rule("//", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
        ],
    ),
    context(
        "directive",
        Tag,
        &[
            include("comments"),
            rule(r"\\$", Tag)
                .enter("line after a backslash")
                .joins_lines(),
        ],
    )
    .line_end(Go::Leave(1)),
    remarks(
        "code that is off",
        Normal,
        &[rule("^#endif", Comment).leave()],
    ),
    line_comment("line comment"),
    block_comment("comment", &[rule(r"\*/", Comment).leave()]),
]);
