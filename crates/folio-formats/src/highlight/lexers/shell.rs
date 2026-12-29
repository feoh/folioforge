//! Command languages: awk and PowerShell.
use super::TokenKind::{
    Alert, BuiltIn, Character, Comment, ControlFlow, Documentation, Error, Extension, Float,
    Function, Keyword, Normal, Number, Operator, Preprocessor, SpecialChar, SpecialString, String,
    Tag, Type, Variable, VerbatimString,
};
use super::table::{Go, Grammar, context, first, include, line_comment, look, rule, words};

pub(super) static POWERSHELL: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("<#", Comment).enter("comment"),
            rule("#", Comment).enter("line comment"),
            words(
                ControlFlow,
                "break catch class continue do else elseif exit finally for foreach if process \
                 return switch throw try until while",
            ),
            words(
                Keyword,
                "begin data dynamicparam end filter function in inlinescript parallel param \
                 sequence trap using workflow",
            ),
            words(
                Function,
                include_str!("words/powershell.txt"),
            ),
            words(
                Type,
                "bool byte char decimal double float int long object sbyte short string switch \
                 uint ulong ushort",
            ),
            rule("@\"$", VerbatimString).enter("expanding here-string"),
            rule("@'$", VerbatimString).enter("here-string"),
            rule("\"", String).enter("string"),
            rule("'", String).enter("raw string"),
            rule(r"\b[a-zA-Z_]\w*(?:-\w+)+", Normal),
            rule(r"\b0[xX][0-9a-fA-F]+", Number).enter("suffix"),
            rule(r"\b\d+\.\d+(?:[eE][-+]?\d+)?", Number).enter("suffix"),
            rule(r"\b\d+(?:[eE][-+]?\d+)?", Number).enter("suffix"),
            include("variables"),
            rule(
                r"(-(?:[ci]?(?:contains|eq|ge|gt|le|like|lt|match|ne|notcontains|notlike|notmatch|replace|split)|and|as|band|bor|bxor|is|isnot|join|not|or|xor))\b",
                Operator,
            ),
            rule(r"(\.)[\pL_]", Operator).enter("member"),
            rule("@\\(", Operator),
            rule(r"(\[)(?i:switch)\]", Operator).enter("switch type"),
            rule(r"[-!%&()*+,./:;<=>?\[\]^{|}~]", Operator),
        ],
    ),
    context("suffix", Normal, &[
        rule(r"\.\.", Operator).leave(),
        rule(r"\.", Number),
        rule(r"[a-zA-Z]+", Type).leave(),
    ])
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context("switch type", Normal, &[rule(r"\w+", Type).leave()]),
    context("member", Normal, &[rule(r"\w+", Function).leave()]).otherwise(Go::Leave(1)),
    context(
        "variables",
        Normal,
        &[
            rule(r"\$\{", Preprocessor).enter("variable in braces"),
            rule(
                r"(?i)\$(?:alias|env|function|global|local|private|script|using|variable)\b",
                Variable,
            )
            .enter("scope"),
            rule(r"\$(?:[$?^]|\w+)", Variable),
        ],
    ),
    context(
        "scope",
        Normal,
        &[
            rule("(:)[^:]", Operator).swap("name in scope"),
        ],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context("name in scope", Normal, &[rule(r"\w+", Variable).leave()]).otherwise(Go::Leave(1)),
    context(
        "variable in braces",
        Variable,
        &[rule(r"\}", Preprocessor).leave()],
    ),
    context(
        "string",
        String,
        &[
            rule("`.", Character),
            rule("\"\"", Character),
            rule("\"", String).leave(),
            include("in strings"),
        ],
    ),
    context(
        "in strings",
        String,
        &[
            rule(r"\$\(", Operator).enter("substitution"),
            include("variables"),
        ],
    ),
    context(
        "substitution",
        Normal,
        &[
            rule(r"\(", Operator).enter("substitution"),
            rule(r"\)", Operator).leave(),
            include("code"),
        ],
    ),
    context(
        "raw string",
        String,
        &[rule("''", Character), rule("'", String).leave()],
    ),
    context(
        "expanding here-string",
        VerbatimString,
        &[rule("^\"@", VerbatimString).leave(), include("in strings")],
    ),
    context(
        "here-string",
        VerbatimString,
        &[rule("^'@", VerbatimString).leave()],
    ),
    context(
        "comment",
        Comment,
        &[
            rule("#>", Comment).leave(),
            first(r"\.", Operator).enter("help keyword"),
            rule(r"\b(?:TODO|FIXME|NOTE|BUG|HACK)\b", Alert),
        ],
    ),
    context(
        "help keyword",
        SpecialString,
        &[
            rule(r"[A-Z]+", Documentation).swap("help argument"),
            look("", Go::Leave(1)),
        ],
    )
    .line_end(Go::Leave(1)),
    context("help argument", SpecialString, &[]).line_end(Go::Leave(1)),
    line_comment("line comment"),
])
.separators("!%&()*+,./:;<=>?[\\]^{|}~")
.ignores_case();

pub(super) static AWK: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("#", Comment).enter("line comment"),
            words(
                ControlFlow,
                "BEGIN BEGINFILE END ENDFILE break case continue default do else exit for if \
                 return switch while",
            ),
            words(
                Keyword,
                "delete function getline in next nextfile print printf",
            ),
            words(
                BuiltIn,
                "ARGC ARGIND ARGV BINMODE CONVFMT ENVIRON ERRNO FIELDWIDTHS FILENAME FNR FPAT FS \
                 IGNORECASE LINT NF NR OFMT OFS ORS PROCINFO RLENGTH RS RSTART RT SUBSEP \
                 TEXTDOMAIN",
            ),
            words(
                Function,
                "and asort asorti atan2 bindtextdomain close compl cos dcgettext exp fflush \
                 gensub gsub index int isarray length log lshift match mktime or patsplit rand \
                 rshift sin split sprintf sqrt srand strftime strtonum sub substr system systime \
                 tolower toupper typeof xor",
            ),
            first("/", Tag).enter("pattern"),
            rule(r"([~=(,])\s*/", Operator).enter("before a pattern"),
            rule("\"", String).enter("string"),
            rule(r"\$\w+", Type),
            rule(r"\b\d+\.\d*(?:[eE][-+]?\d+)?", Float),
            rule(r"\B\.\d+(?:[eE][-+]?\d+)?", Float),
            rule(r"\b\d+", Number),
            rule(r"[-+*/%^!&|=<>?:~,;(){}@]", Operator),
        ],
    ),
    context(
        "before a pattern",
        Normal,
        &[rule(r"\s+", Normal), rule("/", Tag).swap("pattern")],
    ),
    context(
        "pattern",
        SpecialString,
        &[
            rule("/", Tag).leave(),
            include("escapes in a pattern"),
            rule(r"\[\^?", Tag).enter("start of a set"),
            rule(r"[.^$|*+?()\[\]]", Tag),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "escapes in a pattern",
        SpecialString,
        &[
            rule(
                r"(\\)(?:x[0-9a-fA-F]|[$'()*+./0-7<>?SW\[\\\]^`abfnrstvw{|}])",
                Tag,
            )
            .enter("escape in a pattern"),
            rule(r"\\", Tag),
        ],
    ),
    context(
        "escape in a pattern",
        SpecialChar,
        &[rule("x[0-9a-fA-F]{1,2}|[0-7]{1,3}|.", SpecialChar).leave()],
    )
    .line_end(Go::Leave(1)),
    context(
        "start of a set",
        SpecialString,
        &[rule(r"[-\]]", SpecialString).swap("set in a pattern")],
    )
    .otherwise(Go::Swap("set in a pattern"))
    .line_end(Go::Leave(2)),
    context(
        "set in a pattern",
        SpecialString,
        &[
            rule(r"\]", Tag).leave(),
            rule(r"(\\)-", Tag).swap("start of a set"),
            include("escapes in a pattern"),
            rule(r"\[[:.=]", Extension).enter("class in a set"),
            rule(r"(-)(?:[^\]]|$)", Tag),
        ],
    )
    .line_end(Go::Leave(2)),
    context(
        "class in a set",
        Tag,
        &[
            rule(r"[:.=]\]", Extension).leave(),
            rule(
                r"\b(?:alnum|alpha|blank|cntrl|digit|graph|lower|print|punct|space|upper|xdigit)\b",
                Extension,
            ),
            rule(r"\]", Error).leave(),
        ],
    )
    .line_end(Go::Leave(3)),
    context(
        "string",
        String,
        &[
            rule(
                r"\\(?:[abfnrtv\\]|x[0-9a-fA-F]{1,2}|[0-7]{1,3})",
                SpecialChar,
            ),
            rule(r"\\", SpecialChar).enter("bad escape"),
            rule("\"", String).leave(),
        ],
    ),
    context("bad escape", Error, &[rule(".", Error).leave()]).line_end(Go::Leave(1)),
    line_comment("line comment"),
]);
