//! Languages with braces: C#, Kotlin, Scala and Swift.
use super::TokenKind::{
    Alert, Attribute, BaseN, BuiltIn, Character, Comment, ControlFlow, Error, Extension, Float,
    Function, Import, Keyword, Normal, Number, Operator, SpecialChar, SpecialString, String, Tag,
    Type, Variable, VerbatimString,
};
use super::table::{
    Go, Grammar, block_comment, context, embed, first, include, line_comment, look, rule, words,
};

pub(super) const JAVA_CLASSES: &str = include_str!("java_classes.txt");

pub(super) static CSHARP: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("///", Comment).enter("documentation"),
            rule("//", Comment).enter("line comment"),
            rule(r"/\*\*", Comment).enter("documentation block"),
            rule(r"/\*", Comment).enter("comment"),
            first("#(?:region|endregion).*", Number),
            words(
                Keyword,
                "#define #elif #else #endif #error #if #line #undef #warning abstract as base \
                 break case catch checked class continue default delegate do else enum event \
                 explicit extern false finally fixed for foreach goto if implicit in interface \
                 internal is lock namespace new null operator out override params private \
                 protected public readonly ref return sealed sizeof stackalloc static struct \
                 switch this throw true try typeof unchecked unsafe using virtual while",
            ),
            rule(r"\b(yield)\s+(?:return|break)\b", Keyword),
            words(
                Type,
                "bool byte char const decimal double float int long object sbyte short string \
                 uint ulong ushort var void",
            ),
            rule(r"\b(?:get|set)\b", Keyword),
            rule("\"", String).enter("string"),
            rule(r"'(?:\\.|[^'\\])'", Character),
            rule(r"\b(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?[fFdDmM]?", Float),
            rule(r"\.\d+(?:[eE][-+]?\d+)?[fFdDmM]?", Float),
            rule(r"\b0[xX][0-9a-fA-F]+", BaseN),
            rule(r"\b0[0-7]+\b", BaseN),
            rule(r"\b\d+(?:[uU][lL]?|[lL][uU]?)?", Number),
            rule(r"(\.)[\pL_]", Operator).enter("member"),
            rule(r"\b([\pL_]\w*)\s*\(", Function),
            rule(r"[-!%&()*+,./:;<=>?\[\]^{|}~]", Operator),
        ],
    ),
    context("member", Normal, &[rule(r"\w+", Function).leave()]).otherwise(Go::Leave(1)),
    context(
        "string",
        String,
        &[
            rule(
                r#"\\(?:[abefnrtv"'?\\]|x[0-9a-fA-F]{2,3}|[0-7]{1,3})"#,
                SpecialChar,
            ),
            rule("\"", String).leave(),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "documentation",
        Comment,
        &[
            rule(r"</?[\w:]+>?", Keyword).enter("documentation tag"),
            include("alert"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "documentation tag",
        Normal,
        &[
            rule("/?>", Keyword).leave(),
            rule(r"\s+[\w:]+=", Tag),
            rule(r#""[^"]*""#, Type),
            look("", Go::Leave(1)),
        ],
    )
    .line_end(Go::Leave(2)),
    context(
        "alert",
        Comment,
        &[rule(r"\b(?:TODO|FIXME|NOTE|BUG|HACK)\b", Alert)],
    ),
    line_comment("line comment"),
    block_comment("comment", &[rule(r"\*/", Comment).leave()]),
    context(
        "documentation block",
        Comment,
        &[
            rule(r"\*/", Comment).leave(),
            rule(r"</?[\w:]+>?", Keyword).enter("documentation tag"),
            include("alert"),
        ],
    ),
]);

pub(super) static KOTLIN: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            include("comments"),
            words(Keyword, "fun").enter("function"),
            words(Keyword, "class interface object").enter("class"),
            words(Keyword, "val var").enter("variable"),
            words(Keyword, "import package").enter("import"),
            include("words"),
            words(
                Keyword,
                "Boolean Byte Char Double Float Int Long Nothing Short String Unit",
            ),
            rule(
                "@(?:file|get|set|field|param|property|receiver|setparam|delegate)",
                Attribute,
            )
            .enter("annotation target"),
            rule(r"@\w*", Attribute),
            include("values"),
            rule(r"!(?:in|is)\b", Keyword),
            rule(r"[-!%&()*+,./:;<=>?\[\]^{|}~]", Operator),
        ],
    ),
    context(
        "annotation target",
        Normal,
        &[rule(":", Operator), rule(r"\w+", Attribute).leave()],
    )
    .otherwise(Go::Leave(1)),
    context(
        "words",
        Normal,
        &[
            words(
                ControlFlow,
                "break catch continue do else finally for if try when while",
            ),
            words(
                Keyword,
                "abstract annotation as by class companion const constructor crossinline data \
                 dynamic enum external false final fun get import in infix inline inner \
                 interface internal is lateinit noinline null object open operator out override \
                 package private protected public reified return sealed set super tailrec this \
                 throw true typealias typeof val var vararg where",
            ),
        ],
    ),
    context(
        "comments",
        Normal,
        &[
            rule("//", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
        ],
    ),
    context(
        "values",
        Normal,
        &[
            rule("\"\"\"", String).enter("raw string"),
            rule("\"", String).enter("string"),
            rule(
                r#"'(?:\\(?:[btnr'"\\$]|u[0-9a-fA-F]{4})|[ -&(-\[\]-~])'"#,
                Character,
            ),
            rule("'", Error),
            rule(r"\b0[xX][0-9a-fA-F_]+L?\b", BaseN),
            rule(r"\b0[bB][01_]+L?\b", BaseN),
            rule(
                r"\b\d[\d_]*(?:\.[\d_]*(?:[eE][-+]?\d+)?|[eE][-+]?\d+)[fF]?",
                Float,
            ),
            rule(r"\.\d[\d_]*(?:[eE][-+]?\d+)?[fF]?", Float),
            rule(r"\b0\d+\b", Error),
            rule(r"\b\d[\d_]*[uUL]?\b", Number),
            rule(r"\b(?:0|\d+)", Error),
        ],
    ),
    context(
        "function",
        Normal,
        &[
            include("comments"),
            rule("[{=]", Operator).leave(),
            rule("<", Operator).enter("type parameters"),
            rule(r"\(", Operator).enter("parameters"),
            rule(":", Operator).enter("type"),
            include("declaration words"),
            rule(r"@\w+", Attribute),
            rule(r"[.]", Operator),
            rule(r"\b[\pL_]\w*", Function),
        ],
    ),
    context(
        "declaration words",
        Normal,
        &[words(
            Keyword,
            "abstract annotation as class companion const constructor crossinline data enum \
             external final fun infix inline inner interface internal lateinit noinline object \
             open operator out override private protected public reified return sealed tailrec \
             throw val var vararg where in by",
        )],
    ),
    context(
        "type parameters",
        Normal,
        &[
            rule(">", Operator).leave(),
            rule("<", Operator).enter("type parameters"),
            rule(r"[:?]", Operator),
            words(Keyword, "in out reified"),
            rule(r"\b[\pL_]\w*", Type),
        ],
    ),
    // One name, or types in parentheses with the type of a result.
    context(
        "type",
        Normal,
        &[
            rule(r"[\s@]+", Normal),
            rule(r"\(", Operator).swap("type list"),
            rule(r"[\pL_]\w*", Type).swap("after type"),
        ],
    )
    .otherwise(Go::Leave(1)),
    context("after type", Normal, &[rule(r"\?", Operator).leave()]).otherwise(Go::Leave(1)),
    context(
        "type list",
        Normal,
        &[
            rule(r"\)", Operator).swap("result"),
            rule(r"[,?]", Operator),
            rule(r"[\pL_]\w*", Type),
        ],
    ),
    context(
        "result",
        Normal,
        &[rule(r"\s+", Normal), rule("->", Operator).swap("type")],
    )
    .otherwise(Go::Leave(1)),
    context(
        "parameters",
        Normal,
        &[
            include("comments"),
            rule(r"\)", Operator).leave(),
            rule("=", Operator).enter("default value"),
            rule(":", Operator).enter("type"),
            rule(r"[,?]", Operator),
            include("declaration words"),
            rule(r"\b[\pL_]\w*", Variable),
        ],
    ),
    context(
        "default value",
        Normal,
        &[
            include("comments"),
            look(r"[,)]", Go::Leave(1)),
            rule(r"\(", Operator).enter("arguments"),
            include("values"),
            rule(r"[.{}]", Operator),
        ],
    ),
    context(
        "arguments",
        Normal,
        &[
            rule(r"\)", Operator).leave(),
            rule(r"\(", Operator).enter("arguments"),
            include("values"),
            rule(r"[.{}]", Operator),
        ],
    ),
    context(
        "class",
        Normal,
        &[
            include("comments"),
            rule(r"\{", Operator).leave(),
            rule("<", Operator).enter("type parameters"),
            rule(r"\(", Operator).enter("parameters"),
            rule(":", Operator).swap("supertypes"),
            words(Keyword, "class interface object"),
            include("words"),
        ],
    ),
    context(
        "supertypes",
        Normal,
        &[
            include("comments"),
            rule(r"\{", Operator).leave(),
            words(Keyword, "where").swap("class"),
            look(
                r"\b(?:val|var|fun|by|class|interface|object|return|private|protected|public|internal|abstract|open|override|sealed|data|enum|companion|const|lateinit|inline|import|package|typealias|operator|infix|tailrec|external|final|annotation|inner|if|when|for|while|try|throw|null|true|false)\b",
                Go::Leave(1),
            ),
            rule("<", Operator).enter("type parameters"),
            rule(r"\(", Operator).enter("parameters"),
            rule(",", Operator),
            rule(r"\b[\pL_]\w*", Type),
        ],
    ),
    context(
        "variable",
        Normal,
        &[include("comments"), rule(r"[\pL_]\w*", Variable).leave()],
    ),
    context(
        "import",
        Normal,
        &[
            include("comments"),
            words(Keyword, "as").swap("alias"),
            rule(r"[.*;]", Operator),
            rule(r"[\pL_]\w*", Import),
        ],
    )
    .line_end(Go::Leave(1)),
    context("alias", Normal, &[rule(r"[\pL_]\w*", Type).leave()]).line_end(Go::Leave(1)),
    context(
        "string",
        String,
        &[include("in strings"), rule("\"", String).leave()],
    )
    .line_end(Go::Leave(1)),
    context(
        "raw string",
        String,
        &[rule("\"\"\"", String).leave(), include("in strings")],
    ),
    context(
        "in strings",
        String,
        &[
            rule(r#"\\(?:[btnr'"\\$]|u[0-9a-fA-F]{4})"#, SpecialChar),
            rule(r"\\.?", Error),
            rule(r"\$\{", SpecialString).enter("substitution"),
            rule(r"\$(?:[\pL_]\w*)?", SpecialString),
        ],
    ),
    context(
        "substitution",
        Normal,
        &[rule(r"\}", SpecialString).leave(), include("code")],
    ),
    line_comment("line comment"),
    block_comment(
        "comment",
        &[
            rule(r"\*/", Comment).leave(),
            rule(r"/\*", Comment).enter("comment"),
        ],
    ),
]);

pub(super) static SWIFT: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            include("comments"),
            rule(r"@testable\b", Keyword).enter("import"),
            rule(r"@\w+", Attribute),
            words(Keyword, "import").enter("import"),
            words(Keyword, "func").enter("function"),
            words(Keyword, "class enum extension protocol struct").enter("type"),
            words(Keyword, "let var").enter("variable"),
            include("words"),
            rule("\"\"\"", String).enter("text"),
            rule("\"", String).enter("string"),
            rule(r"'(?:\\.|[^'\\])'", Character),
            rule(r"\b0x[0-9a-fA-F_]+(?:\.[0-9a-fA-F_]+)?[pP][-+]?\d+", Float),
            rule(r"\b0x[0-9a-fA-F_]+", BaseN),
            rule(r"\b0b[01_]+", BaseN),
            rule(
                r"\b\d[\d_]*(?:\.[\d_]*(?:[eE][-+]?\d+)?|[eE][-+]?\d+)",
                Float,
            ),
            rule(r"\.\d[\d_]*(?:[eE][-+]?\d+)?", Float),
            rule(r"\b0\d+\b", Error),
            rule(r"\b\d[\d_]*\b", Number),
            rule(r"\b\d+", Error),
            rule(r"[-!%&()*+,./:;<=>?\[\]^{|}~]", Operator),
        ],
    ),
    context(
        "comments",
        Normal,
        &[
            rule("//", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
        ],
    ),
    context(
        "words",
        Normal,
        &[
            words(
                ControlFlow,
                "actor async await break case catch continue defer do else fallthrough \
                 fatalError for guard if in inout repeat switch try while",
            ),
            words(
                Keyword,
                "as class default deinit didSet dynamic enum extension false fileprivate final \
                 func get import infix init internal is lazy let mutating nil nonmutating \
                 operator override private protocol public required rethrows return self set \
                 static struct super throw throws true typealias unowned var weak where willSet",
            ),
        ],
    ),
    context(
        "function",
        Normal,
        &[
            include("comments"),
            rule(r"\{", Operator).leave(),
            rule("<", Operator).enter("type parameters"),
            rule(r"\(", Operator).enter("parameters"),
            include("function words"),
            rule(r"->", Normal),
            rule(r"\.", Operator),
            rule(r"\b[\pL_]\w*", Function),
            look(r"[=+*/%<>!&|^~]", Go::Leave(1)),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "function words",
        Normal,
        &[words(
            Keyword,
            "as class default dynamic extension fileprivate final func get import init internal \
             lazy let mutating override private protocol public rethrows return set static \
             struct throws typealias var where",
        )],
    ),
    context(
        "type parameters",
        Normal,
        &[
            rule(">", Operator).leave(),
            rule("<", Operator).enter("type parameters"),
            rule("[:,&.]", Operator),
            rule(r"\b[\pL_]\w*", Type),
        ],
    ),
    context(
        "parameters",
        Normal,
        &[
            include("comments"),
            rule(r"\)", Operator).leave(),
            rule("=", Operator).enter("default value"),
            rule(":", Operator).enter("parameter type"),
            rule(r"[,?]", Operator),
            words(Keyword, "as"),
            rule(r"\b[\pL_]\w*", Variable),
        ],
    ),
    context(
        "parameter type",
        Normal,
        &[
            rule(r"[\s\[@]+", Normal),
            rule(r"\(", Operator).swap("type list"),
            rule(r"\b[\pL_]\w*", Type).leave(),
        ],
    )
    .otherwise(Go::Leave(1)),
    context(
        "type list",
        Normal,
        &[
            rule(r"\)", Operator).swap("result"),
            rule(r"[,?]", Operator),
            rule(r"[\pL_]\w*", Type),
        ],
    ),
    context(
        "result",
        Normal,
        &[
            rule(r"\s+", Normal),
            rule("->", Operator).swap("parameter type"),
        ],
    )
    .otherwise(Go::Leave(1)),
    context(
        "default value",
        Normal,
        &[
            look(r"[,)]", Go::Leave(1)),
            words(Normal, "false nil self true"),
            include("code"),
        ],
    ),
    context(
        "type",
        Normal,
        &[
            include("comments"),
            rule(r"\{", Operator).leave(),
            rule("<", Operator).enter("type parameters"),
            rule(":", Operator).swap("supertypes"),
            look(r"\b(?:func|var|let|where)\b", Go::Leave(1)),
            rule(r"\.", Operator).leave(),
        ],
    ),
    context(
        "supertypes",
        Normal,
        &[
            include("comments"),
            rule(r"\{", Operator).leave(),
            words(Keyword, "where").leave(),
            rule("<", Operator).enter("type parameters"),
            rule("[,.&]", Operator),
            rule(r"\b[\pL_]\w*", Type),
        ],
    ),
    context("variable", Normal, &[rule(r"[\pL_]\w*", Variable).leave()]).line_end(Go::Leave(1)),
    context(
        "import",
        Normal,
        &[
            include("comments"),
            rule(r"\.", Operator),
            rule(r"[\pL_]\w*", Import),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "string",
        String,
        &[include("in strings"), rule("\"", String).leave()],
    )
    .line_end(Go::Leave(1)),
    context(
        "text",
        String,
        &[rule("\"\"\"", String).leave(), include("in strings")],
    ),
    context(
        "in strings",
        String,
        &[rule(r#"\\[btnr0'"\\]"#, SpecialChar), rule(r"\\.?", Error)],
    ),
    line_comment("line comment"),
    block_comment(
        "comment",
        &[
            rule(r"\*/", Comment).leave(),
            rule(r"/\*", Comment).enter("comment"),
        ],
    ),
]);

/// The length of the documentation comment at the start of the text.
pub(super) fn documentation_length(text: &str) -> usize {
    if !text.starts_with("/**") || text.starts_with("/**/") {
        return 0;
    }
    text[3..]
        .find("*/")
        .map_or(text.len(), |index| index + "/***/".len())
}

pub(super) static SCALA: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            embed(documentation_length, super::java::documentation),
            rule("//", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
            words(
                Keyword,
                "abstract class def extends false final forSome implicit import lazy new null \
                 object override package private protected sealed super this trait true type val \
                 var with",
            ),
            words(
                ControlFlow,
                "case catch do else finally for if match return throw try while yield",
            ),
            words(
                BuiltIn,
                "Actor AnyRef ArrayBuffer Char Function Int ListBuffer None Ordered Pair \
                 PartialFunction Predef Seq Some Stream Symbol Unit Value",
            ),
            words(
                Extension,
                "Any Buffer Console Double Enumeration Level Option Source",
            ),
            words(Extension, JAVA_CLASSES),
            rule("\"\"\"", String).enter("text"),
            rule("\"", String).enter("string"),
            rule("raw\"", VerbatimString).enter("raw string"),
            rule("[sf]\"\"\"", SpecialString).enter("interpolated text"),
            rule("[sf]\"", SpecialString).enter("interpolated string"),
            rule(
                r#"'(?:\\(?:[btnfr'"\\]|u[0-9a-fA-F]{4})|[^'\\])'"#,
                Character,
            ),
            rule("'", Error),
            rule(r"\b\d+\.\d*(?:[eE][-+]?\d+)?[fFdD]?", Float),
            rule(r"\.\d+(?:[eE][-+]?\d+)?[fFdD]?", Float),
            rule(r"\b0[xX][0-9a-fA-F]+", BaseN).enter("suffix"),
            rule(r"\b\d+L?", Number),
            rule(r"\b([\pL_]\w*)\s*\(", Function),
            rule(r"[-!%&()*+,./:;<=>?\[\]^{|}~]", Operator),
        ],
    ),
    context("suffix", Normal, &[rule("L", Number).leave()]).otherwise(Go::Leave(1)),
    context(
        "string",
        String,
        &[include("in strings"), rule("\"", String).leave()],
    )
    .line_end(Go::Leave(1)),
    context(
        "text",
        String,
        &[rule("\"\"\"+", String).leave(), include("in strings")],
    ),
    context("raw string", String, &[rule("\"", VerbatimString).leave()]).line_end(Go::Leave(1)),
    context(
        "interpolated string",
        String,
        &[
            include("substitutions"),
            include("in strings"),
            rule("\"", SpecialString).leave(),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "interpolated text",
        String,
        &[
            rule("\"\"\"+", SpecialString).leave(),
            include("substitutions"),
            include("in strings"),
        ],
    ),
    context(
        "in strings",
        String,
        &[
            rule(r#"\\(?:[btnfr'"\\]|u[0-9a-fA-F]{4})"#, Character),
            rule(r"\\.?", Error),
        ],
    ),
    context(
        "substitutions",
        String,
        &[
            rule(r"\$\$", Character),
            rule(r"\$\{", SpecialString).enter("substitution"),
            rule(
                r"\$[\pL_]\w*(?:%[-#+ 0,(]*\d*(?:\.\d+)?[a-zA-Z])?",
                SpecialString,
            ),
        ],
    ),
    context(
        "substitution",
        Normal,
        &[rule(r"\}", SpecialString).leave(), include("code")],
    ),
    line_comment("line comment"),
    block_comment("comment", &[rule(r"\*/", Comment).leave()]),
]);
