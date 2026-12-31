//! The markup of MediaWiki.
use super::TokenKind::{Attribute, Comment, Keyword, Normal, Number, String, Tag};
use super::table::{Go, Grammar, block_comment, context, include, look, rule};

/// A heading, which ends with as many marks as it starts with.
macro_rules! heading {
    ($marks:literal) => {
        context(
            $marks,
            Normal,
            &[
                rule(concat!($marks, r"\s*$"), Attribute),
                include("marks"),
                rule(r"[^\w\s]", Keyword),
            ],
        )
        .line_end(Go::Leave(1))
    };
}

/// The start tag of an element whose text has no markup.
macro_rules! verbatim_tag {
    ($name:literal, $text:literal) => {
        context(
            $name,
            Normal,
            &[rule(">", Keyword).swap($text), include("parts of a tag")],
        )
        .otherwise(Go::Leave(1))
    };
}

macro_rules! verbatim_text {
    ($name:literal, $end:literal, $kind:ident) => {
        context($name, Normal, &[rule($end, $kind).leave()])
    };
}

pub(super) static MEDIAWIKI: Grammar = Grammar::new(&[
    context(
        "line",
        Normal,
        &[
            rule("^ .*", Normal),
            rule("^(=====)(?:[^=]|$)", Attribute).enter("====="),
            rule("^(====)(?:[^=]|$)", Attribute).enter("===="),
            rule("^(===)(?:[^=]|$)", Attribute).enter("==="),
            rule("^(==)(?:[^=]|$)", Attribute).enter("=="),
            rule("^----+", Number),
            rule("^[*#:;]*;", Number).enter("term"),
            include("list mark"),
            rule(r"^\{\|", Number).enter("start of a table"),
        ],
    )
    .otherwise(Go::Enter("text")),
    context("list mark", Normal, &[rule("^[*#:]+", Number)]),
    heading!("====="),
    heading!("===="),
    heading!("==="),
    heading!("=="),
    context("term", Keyword, &[rule(":", Number).swap("text")]).line_end(Go::Leave(1)),
    context("text", Normal, &[include("inline")]).line_end(Go::Leave(1)),
    context(
        "start of a table",
        Normal,
        &[
            rule(r"[A-Za-z_]\w*|=", Tag),
            rule("\"[^\"]*\"|'[^']*'", String),
        ],
    )
    .line_end(Go::Swap("line in a table")),
    context(
        "line in a table",
        Normal,
        &[
            rule(r"^\|\}", Number).leave(),
            rule(r"^\|-", Number).enter("row"),
            rule(r"^(?:\|\+?|!)", Number).enter("start of a cell"),
            include("line"),
        ],
    )
    .otherwise(Go::Enter("text")),
    context("row", Normal, &[]).line_end(Go::Leave(1)),
    context(
        "start of a cell",
        Normal,
        &[look(
            r#"\s*\w+\s*=\s*(?:"[^"]*"|'[^']*')"#,
            Go::Swap("attributes of a cell"),
        )],
    )
    .otherwise(Go::Swap("cell"))
    .line_end(Go::Leave(1)),
    context(
        "attributes of a cell",
        Normal,
        &[
            rule(r"\s+", Normal),
            rule(r#"(\w+)\s*=\s*["']"#, Tag),
            rule("=", Tag),
            rule("\"[^\"]*\"|'[^']*'", String),
            rule(r"\|", Number).swap("cell"),
        ],
    )
    .otherwise(Go::Swap("cell"))
    .line_end(Go::Leave(1)),
    context(
        "cell",
        Normal,
        &[
            rule(r"\|\||!!", Number).swap("start of a cell"),
            include("inline"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "inline",
        Normal,
        &[
            include("marks"),
            rule(r"(\[)(?:(?:https?|ftp)://|//|mailto:)[^\s\]]", Number).enter("target of a link"),
            rule(
                r"\b(?:(?:https?|ftp)://|mailto:)[^\s\[\]|}]*[^\s\[\]|}!,.?:]",
                Tag,
            ),
        ],
    ),
    context(
        "marks",
        Normal,
        &[
            rule("<!--", Comment).enter("comment"),
            rule("'''''", Number).enter("bold and italic"),
            rule("'''", Number).enter("bold"),
            rule("''", Number).enter("italic"),
            rule("~{3,5}", Number),
            rule(r"\[\[", Number).enter("target"),
            rule(r"(\{\{\{)(?:[^{]|$)", Number).enter("parameter"),
            rule(r"\{\{", Number).enter("name of a template"),
            rule(r"<nowiki\s*/>", Number),
            rule("<nowiki>", Number).enter("text of nowiki"),
            rule("<pre", Keyword).enter("tag pre"),
            rule("<source", Keyword).enter("tag source"),
            rule("<syntaxhighlight", Keyword).enter("tag syntaxhighlight"),
            rule(r"</?[\pL_][\w-]*", Keyword).enter("tag"),
            rule(r"&(?:#\d+|#[xX][0-9A-Fa-f]+|\pL\w*);", Number),
        ],
    ),
    context(
        "bold and italic",
        Normal,
        &[
            rule("'''''", Number).leave(),
            rule("''", Number).swap("bold"),
            include("inline"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "bold",
        Normal,
        &[
            rule("'''", Number).leave(),
            rule("''", Number).enter("italic in bold"),
            include("inline"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "italic in bold",
        Normal,
        &[
            rule("'''", Number).go(Go::Leave(2)),
            rule("''", Number).leave(),
            include("inline"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "italic",
        Normal,
        &[
            rule("'''", Number).enter("bold in italic"),
            rule("''", Number).leave(),
            include("inline"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "bold in italic",
        Normal,
        &[
            rule("'''", Number).leave(),
            rule("''", Normal),
            include("inline"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "target",
        Tag,
        &[
            rule(r"\]\]", Number).leave(),
            rule(r"\|", Number).swap("label"),
            rule("#", Number),
            rule(r"\{\{", Number).enter("name of a template"),
            rule("[A-Za-z0-9_]+", Normal),
        ],
    ),
    context(
        "label",
        Normal,
        &[
            rule(r"\]\]", Number).leave(),
            rule(r"\|", Number),
            rule(r"\[\[", Normal),
            include("inline"),
        ],
    ),
    context(
        "target of a link",
        Tag,
        &[
            rule(r"\]", Number).leave(),
            rule(r"\s+", Number).swap("label of a link"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "label of a link",
        Normal,
        &[
            rule(r"\]", Number).leave(),
            rule(r"\[\[", Normal),
            include("inline"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "name of a template",
        Tag,
        &[
            rule(r"\}\}", Number).leave(),
            rule(r"\|", Number).swap("argument"),
            include("marks"),
        ],
    ),
    context(
        "argument",
        Normal,
        &[
            rule("=", Number).swap("value of an argument"),
            include("value of an argument"),
        ],
    ),
    context(
        "value of an argument",
        Normal,
        &[
            rule(r"\}\}", Number).leave(),
            rule(r"\|", Number).swap("argument"),
            include("list mark"),
            include("inline"),
        ],
    ),
    context(
        "parameter",
        Normal,
        &[
            rule(r"\}\}\}", Number).leave(),
            rule(r"\|", Number),
            include("inline"),
        ],
    ),
    context(
        "tag",
        Normal,
        &[rule(">", Keyword).leave(), include("parts of a tag")],
    )
    .otherwise(Go::Leave(1)),
    verbatim_tag!("tag pre", "text of pre"),
    verbatim_tag!("tag source", "text of source"),
    verbatim_tag!("tag syntaxhighlight", "text of syntaxhighlight"),
    verbatim_text!("text of nowiki", "</nowiki>", Number),
    verbatim_text!("text of pre", "</pre>", Keyword),
    verbatim_text!("text of source", "</source>", Keyword),
    verbatim_text!("text of syntaxhighlight", "</syntaxhighlight>", Keyword),
    context(
        "parts of a tag",
        Normal,
        &[rule(r"\s+", Keyword), rule(r"\w+", Tag).enter("attribute")],
    ),
    context(
        "attribute",
        Normal,
        &[rule(r"\s+", Normal), rule("=", Tag).swap("value")],
    )
    .otherwise(Go::Leave(2)),
    context(
        "value",
        Normal,
        &[
            rule(r"\s+", Normal),
            rule(r"[A-Za-z_]\w*", String).leave(),
            rule("\"", String).swap("string"),
            rule("'", String).swap("single string"),
        ],
    )
    .otherwise(Go::Leave(2)),
    context("string", String, &[rule("\"", String).leave()]),
    context("single string", String, &[rule("'", String).leave()]),
    block_comment("comment", &[rule("-->", Comment).leave()]),
]);
