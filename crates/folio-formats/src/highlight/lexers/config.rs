//! Languages for settings and interfaces: Debian control files, desktop entries,
//! GraphQL, INI files, Nix, Protocol Buffers and Terraform.
use super::TokenKind::{
    Attribute, BaseN, BuiltIn, Character, Comment, Constant, ControlFlow, Error, Float, Keyword,
    Normal, Number, Operator, SpecialChar, SpecialString, String, Tag, Type, Variable,
};
use super::table::{
    Go, Grammar, block_comment, context, first, include, line_comment, look, rule, words,
};

pub(super) static INI: Grammar = Grammar::new(&[
    context(
        "key",
        Type,
        &[
            first("[;#]", Comment).enter("line comment"),
            rule(r"\[.*\]", Keyword),
            rule("=", Tag).enter("value"),
        ],
    ),
    context(
        "value",
        String,
        &[
            rule(r"\s+", String),
            rule(r"-?\d+\.\d*$", Float),
            rule(r"(-?\d+)(?:[eE][-+]?\d+)?$", Number),
            rule(
                r"((?i:default|defaults|localhost|normal|null|on|off|yes|no|true|false)|E_\w+)\s*$",
                Keyword,
            ),
            look("", Go::Swap("text")),
        ],
    )
    .line_end(Go::Leave(1)),
    context("text", String, &[]).line_end(Go::Leave(1)),
    line_comment("line comment"),
]);

pub(super) static GRAPHQL: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("#", Comment).enter("line comment"),
            words(
                Keyword,
                "enum extend fragment implements input interface mutation on query scalar schema \
                 subscription type union",
            ),
            words(Type, "Boolean Float ID Int String"),
            words(Constant, "false null true"),
            rule("\"\"\"", String).enter("text"),
            rule("\"", String).enter("string"),
            rule(r"@\w+", Attribute),
            rule(r"\$\w+", Variable),
            rule(r"\b\d+\.\d+(?:[eE][-+]?\d+)?", Float),
            rule(r"\b\d+", Number),
        ],
    ),
    context(
        "string",
        String,
        &[
            rule(r#"\\[bfnrt"'\\/]"#, Character),
            rule("\"", String).leave(),
        ],
    ),
    context(
        "text",
        String,
        &[
            rule(r#"\\[bfnrt"'\\/]"#, Character),
            rule("\"\"\"", String).leave(),
        ],
    ),
    line_comment("line comment"),
]);

pub(super) static PROTOBUF: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("//", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
            words(
                Keyword,
                "default enum extend extensions false import message oneof option optional \
                 package packed repeated required reserved returns rpc service true",
            ),
            words(
                Type,
                "bool bytes double fixed32 fixed64 float int32 int64 sfixed32 sfixed64 sint32 \
                 sint64 string uint32 uint64",
            ),
            words(Float, "inf nan"),
            rule("\"", String).enter("string"),
            rule("'", String).enter("single string"),
            rule(r"\b0[xX][0-9a-fA-F]+", BaseN),
            rule(r"\b0[0-7]+\b", BaseN),
            rule(r"\b\d+\.\d*(?:[eE][-+]?\d+)?", Float),
            rule(r"\b\d+", Number),
            rule("[=:]", Operator),
        ],
    ),
    context(
        "string",
        String,
        &[include("escapes"), rule("\"", String).leave()],
    )
    .line_end(Go::Leave(1)),
    context(
        "single string",
        String,
        &[include("escapes"), rule("'", String).leave()],
    )
    .line_end(Go::Leave(1)),
    context(
        "escapes",
        String,
        &[
            rule(
                r#"\\(?:[abfnrtv"'?\\]|x[0-9a-fA-F]{1,2}|[0-7]{1,3}|u[0-9a-fA-F]{4}|U[0-9a-fA-F]{8})"#,
                Character,
            ),
            rule(r"\\", Error),
        ],
    ),
    line_comment("line comment"),
    block_comment("comment", &[rule(r"\*/", Comment).leave()]),
]);

pub(super) static NIX: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[include("expression"), rule(r"\?", Operator)],
    ),
    context(
        "expression",
        Normal,
        &[
            rule("#", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
            words(Keyword, "let").enter("bindings of let"),
            words(Keyword, "with assert").enter("until a semicolon"),
            words(Keyword, "if then else or rec"),
            words(
                BuiltIn,
                "abort baseNameOf builtins derivation dirOf fetchTarball import isNull map \
                 removeAttrs throw toString",
            ),
            words(Constant, "false null true"),
            rule(r"(@)[\pL_]", Normal).enter("name of an argument"),
            rule(r"([A-Za-z_][A-Za-z0-9_'-]{0,60})\s*:", Variable).enter("argument"),
            rule("<", Normal).enter("path in angles"),
            rule(
                r"(?:\b|\.)[A-Za-z0-9_.+-]{0,60}(?:/[A-Za-z0-9_.+-]+)+|(?:/[A-Za-z0-9_.+-]+)+",
                SpecialString,
            ),
            rule("''", String).enter("text"),
            rule("\"", String).enter("string"),
            rule(r"\b\d+\.\d*(?:[eE][-+]?\d+)?", Float),
            rule(r"\B\.\d+(?:[eE][-+]?\d+)?", Float),
            rule(r"\b\d+", Number),
            rule(r"(\.)[\pL_]", Operator).enter("member"),
            rule(r"\$\{", SpecialChar).enter("substitution"),
            rule(r"[\pL_][\w']*", Normal),
            rule(r"\(", Operator).enter("parentheses"),
            rule(r"\[", Operator).enter("list"),
            rule(r"\{", Operator).enter("bindings"),
            rule(r"//|\+\+|&&|\|\||!=|[-+*/!.?]", Operator),
        ],
    ),
    context("member", Normal, &[rule(r"[\pL_][\w']*", Normal).leave()]),
    context(
        "name of an argument",
        Normal,
        &[rule(r"[\pL_][\w'-]*", Variable).swap("argument")],
    ),
    context(
        "argument",
        Normal,
        &[rule(r"\s+", Normal), rule(":", Operator).leave()],
    )
    .otherwise(Go::Leave(1)),
    context(
        "until a semicolon",
        Normal,
        &[
            rule(";", Operator).leave(),
            look(r"[})\]]", Go::Leave(1)),
            include("expression"),
        ],
    ),
    context(
        "parentheses",
        Normal,
        &[rule(r"\)", Operator).leave(), include("expression")],
    ),
    context(
        "list",
        Normal,
        &[rule(r"\]", Operator).leave(), include("expression")],
    ),
    context(
        "bindings of let",
        Normal,
        &[words(Keyword, "in").leave(), include("in bindings")],
    ),
    context(
        "bindings",
        Normal,
        &[
            rule(r"\}", Operator).swap("after bindings"),
            words(Keyword, "inherit").enter("inherited names"),
            rule(r"\.\.\.", Operator),
            rule(",", Operator),
            rule(r"\?", Operator).enter("default value"),
            include("in bindings"),
        ],
    ),
    // The colon of a function whose argument is a set does not stand out.
    context("after bindings", Normal, &[rule(":", Normal).leave()]).otherwise(Go::Leave(1)),
    context(
        "in bindings",
        Normal,
        &[
            rule("#", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
            rule(r"[\pL_][\w'-]*", Variable),
            rule("\"", String).enter("string"),
            rule(r"\$\{", SpecialChar).enter("substitution"),
            rule("=", Operator).enter("until a semicolon"),
        ],
    ),
    context(
        "inherited names",
        Normal,
        &[
            rule(";", Operator).leave(),
            rule(r"\(", Operator).enter("parentheses"),
            rule(r"[\pL_][\w'-]*", Variable),
        ],
    ),
    context(
        "default value",
        Normal,
        &[look("[,}]", Go::Leave(1)), include("expression")],
    ),
    context(
        "path in angles",
        Normal,
        &[rule("[\\w.+-]+(?:/[\\w.+-]+)+", SpecialString).leave()],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context(
        "string",
        String,
        &[
            rule(r"\\.", SpecialChar),
            rule(r"\$\{", SpecialChar).enter("substitution"),
            rule("\"", String).leave(),
        ],
    ),
    context(
        "text",
        String,
        &[
            rule(r"''(?:\$|'|\\.)", SpecialChar),
            rule(r"\$\{", SpecialChar).enter("substitution"),
            rule("''", String).leave(),
        ],
    ),
    context(
        "substitution",
        Normal,
        &[rule(r"\}", SpecialChar).leave(), include("expression")],
    ),
    line_comment("line comment"),
    block_comment("comment", &[rule(r"\*/", Comment).leave()]),
]);

pub(super) static TERRAFORM: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("#", Comment).enter("line comment"),
            words(
                Keyword,
                "backend content data dynamic locals module output provider provisioner \
                 required_providers required_version resource source terraform variable",
            ),
            words(ControlFlow, "for if in"),
            words(Attribute, "count depends_on for_each lifecycle"),
            words(Variable, "each false local null self true var"),
            words(Type, "any bool list map number object set string tuple"),
            words(BuiltIn, include_str!("words/terraform.txt")),
            rule("\"", String).enter("string"),
            rule(r"\b\d+\.\d*", Float),
            rule(r"\B\.\d+", Float),
            rule(r"\b\d+", Number),
            rule(r"\.\.\.|=>|[-+*/%!&|=<>;\\]", Operator),
        ],
    ),
    context(
        "string",
        String,
        &[
            rule(r"\$\{", SpecialString).enter("substitution"),
            rule("\"", String).leave(),
        ],
    ),
    context(
        "substitution",
        Variable,
        &[rule(r"\}", SpecialString).leave()],
    ),
    line_comment("line comment"),
]);

pub(super) static DESKTOP: Grammar = Grammar::new(&[
    context(
        "key",
        Type,
        &[
            rule(r"^\[.*\]$", Keyword),
            first("#", Comment).enter("line comment"),
            rule(r"\[.*\]", Number).enter("value"),
            rule("=", Normal).enter("value"),
        ],
    ),
    context("value", Normal, &[]).line_end(Go::Leave(1)),
    line_comment("line comment"),
]);

pub(super) static DEBIAN_CONTROL: Grammar = Grammar::new(&[
    context(
        "field",
        Normal,
        &[
            rule(
                "^(?:Breaks|Build-Conflicts|Build-Conflicts-Indep|Build-Depends|\
                 Build-Depends-Indep|Conflicts|Depends|Enhances|Pre-Depends|Provides|Recommends|\
                 Replaces|Suggests):",
                Keyword,
            )
            .enter("relations"),
            rule("^[^ :]*:", Keyword).enter("value"),
            rule("^ ", Type).enter("value"),
        ],
    ),
    context(
        "value",
        Type,
        &[
            rule("<.*?@.*?>", Tag),
            rule(r"\$\{", Keyword).enter("substitution"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "relations",
        Type,
        &[
            rule(r"[(\[]", Keyword).enter("restriction"),
            rule("[,|]", Keyword),
            include("value"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "restriction",
        Number,
        &[
            rule(r"[)\]]", Keyword).leave(),
            rule("[!<=>]", Keyword),
            rule(r"\$\{", Keyword).enter("substitution"),
        ],
    )
    .line_end(Go::Leave(1)),
    context("substitution", Variable, &[rule(r"\}", Keyword).leave()]).line_end(Go::Leave(1)),
]);
