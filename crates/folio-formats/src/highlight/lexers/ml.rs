//! Languages of the ML family: F# and OCaml.
use super::TokenKind::{
    BaseN, Character, Comment, Float, Keyword, Normal, Number, Operator, SpecialChar, String, Tag,
    Type,
};
use super::table::{Go, Grammar, block_comment, context, first, line_comment, rule, words};

pub(super) static FSHARP: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            first("(?:#(?:if|r|nowarn|load|line|I)\\b).*", Tag),
            rule("//", Normal).enter("line comment"),
            rule(r"\(\*", Comment).enter("comment"),
            words(
                Tag,
                "#I #else #endif #if #light #line #load #nowarn #r #time module open",
            ),
            words(
                Keyword,
                "abstract and as assert base begin class delegate do done downto elif else \
                 exception extern false for fun function functor global if in inherit inline \
                 internal lazy let match member mutable namespace new not null object of or \
                 override private public rec ref return sig static struct then to true try type \
                 upcast use val void when while with yield",
            ),
            words(
                Type,
                "bigint bool byte char decimal double float float32 int int16 int64 nativeint \
                 option sbyte seq single string uint16 uint32 uint64 unativeint unit",
            ),
            rule("<<", String).enter("text after a composition"),
            rule("\"", String).enter("string"),
            rule(
                r#"'(?:\\(?:[abfnrtv"'\\0]|u[0-9a-fA-F]{4})|[^'\\])'"#,
                Character,
            ),
            rule(r"\b0[xX][0-9a-fA-F_]+|\b0[bB][01_]+|\b0[oO][0-7_]+", BaseN),
            rule(r"\b\d[\d_]*(?:\.\d*(?:[eE][-+]?\d+)?|[eE][-+]?\d+)", Float),
            rule(r"\b\d[\d_]*", Number),
            rule(r"\b\p{Lu}[\w']*\s*", Normal).enter("after a module"),
            rule(r"\b[\p{Ll}_][\w']*", Normal),
            rule(r"\[[<|]|[>|]\]|[()\[\]{}]", Operator),
        ],
    ),
    // Pandoc reads the operator that composes functions as the start of a text.
    context(
        "text after a composition",
        String,
        &[rule(">>", String).leave()],
    ),
    context("after a module", Normal, &[rule(r"\.", Keyword).leave()])
        .otherwise(Go::Leave(1))
        .line_end(Go::Leave(1)),
    context(
        "string",
        String,
        &[
            rule(r#"\\[abfnrtv"'\\0]"#, SpecialChar),
            rule("\"", String).leave(),
        ],
    ),
    line_comment("line comment"),
    block_comment(
        "comment",
        &[
            rule(r"\*\)", Comment).leave(),
            rule(r"\(\*", Comment).enter("comment"),
        ],
    ),
]);

pub(super) static OCAML: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            first(r"#[a-z_]\w*.*", Tag),
            rule(r"\(\*", Comment).enter("comment"),
            words(
                Keyword,
                "and as asr assert begin class constraint do done downto else end exception \
                 external false for fun function functor if in include inherit initializer land \
                 lazy let lor lsl lsr lxor match method mod module mutable new nonrec object of \
                 open or private rec sig struct then to true try type val virtual when while with",
            ),
            words(Type, include_str!("words/ocaml.txt")),
            rule("\"", String).enter("string"),
            rule(r"\{[a-z_]*\|", String).enter("quoted string"),
            rule(
                r#"'(?:\\(?:[ntbr'"\\ ]|\d{3}|x[0-9a-fA-F]{2})|[^'\\])'"#,
                Character,
            ),
            rule(r"'[\pL_]\w*", Normal),
            rule(
                r"\b0[xX][0-9a-fA-F_]+[lLn]?|\b0[bB][01_]+[lLn]?|\b0[oO][0-7_]+[lLn]?",
                BaseN,
            ),
            rule(
                r"\b\d[\d_]*(?:\.\d[\d_]*(?:[eE][-+]?\d+)?|[eE][-+]?\d+)",
                Float,
            ),
            rule(r"\b\d[\d_]*[lLn]?", Number),
            rule(r"\b[\pL_][\w']*", Normal),
        ],
    ),
    context(
        "string",
        String,
        &[
            rule(r"\\$", Character),
            rule(r#"\\(?:[ntbr'"\\ ]|\d{3}|x[0-9a-fA-F]{2})"#, Character),
            rule("\"", String).leave(),
        ],
    ),
    context(
        "quoted string",
        String,
        &[rule(r"\|[a-z_]*\}", String).leave()],
    ),
    block_comment(
        "comment",
        &[
            rule(r"\*\)", Comment).leave(),
            rule(r"\(\*", Comment).enter("comment"),
            rule("\"[^\"]*\"", Comment),
            rule(r"(@[a-z]+\s*)", Tag),
        ],
    ),
]);
