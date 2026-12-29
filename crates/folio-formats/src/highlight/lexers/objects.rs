//! Languages with braces and objects: Dart, Groovy and Objective-C.
use super::TokenKind::{
    Attribute, BaseN, BuiltIn, Character, Comment, Constant, ControlFlow, Error, Float, Function,
    Import, Keyword, Normal, Number, Operator, Preprocessor, SpecialChar, SpecialString, String,
    Type,
};
use super::curly::{JAVA_CLASSES, documentation_length};
use super::doxygen;
use super::table::{
    Go, Grammar, block_comment, context, embed, include, line_comment, rule, words,
};

pub(super) static OBJECTIVE_C: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("^#(?:import|include)", Preprocessor).enter("include"),
            rule("^#", Preprocessor).enter("preprocessor"),
            embed(doxygen::block_length, doxygen::whole),
            embed(doxygen::lines_length, doxygen::lines),
            rule("//", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
            words(
                Keyword,
                "@class @defs @encode @end @implementation @interface @private @protected \
                 @protocol @public @selector break case continue default do else enum extern for \
                 goto if return self sizeof struct super switch typedef union while",
            ),
            words(
                Type,
                "auto char const double float int long register short signed static unsigned \
                 void volatile",
            ),
            rule(r"@\d\w*", Normal),
            rule("@?\"", String).enter("string"),
            rule(
                r#"'(?:\\(?:[abefnrtv"'?\\]|x[0-9a-fA-F]+|[0-7]{1,3})|[^'\\])'"#,
                Character,
            ),
            rule(r"\b\d+\.\d*(?:[eE][-+]?\d+)?[fFlL]?", Float),
            rule(r"\B\.\d+(?:[eE][-+]?\d+)?[fFlL]?", Float),
            rule(r"\b0[xX][0-9a-fA-F]+", BaseN),
            rule(r"\b0[0-7]+\b", BaseN),
            rule(r"\b\d+(?:[uU][lL]{0,2}|[lL]{1,2}[uU]?)?", Number),
            rule(r"[-!%&()*+,./:;<=>?\[\]^{|}~]", Operator),
        ],
    ),
    context(
        "include",
        Preprocessor,
        &[rule("<[^>]*>", Import), include("preprocessor")],
    )
    .line_end(Go::Leave(1)),
    context(
        "preprocessor",
        Preprocessor,
        &[
            rule(r"\\$", Preprocessor).joins_lines(),
            rule("\"[^\"]*\"", Import),
            rule(r"<[^\s>]*>", Import),
            rule("//", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "string",
        String,
        &[
            rule(r"\\$", String).joins_lines(),
            rule(
                r#"\\(?:[abefnrtv"'?\\]|x[0-9a-fA-F]+|[0-7]{1,3})"#,
                SpecialChar,
            ),
            rule("\"", String).leave(),
        ],
    )
    .line_end(Go::Leave(1)),
    line_comment("line comment"),
    block_comment("comment", &[rule(r"\*/", Comment).leave()]),
]);

pub(super) static GROOVY: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            embed(documentation_length, super::java::documentation),
            rule("//", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
            words(
                Keyword,
                "abstract as assert class default enum extends false implements import in \
                 instanceof interface native new null package super this throws trait true var",
            ),
            words(
                ControlFlow,
                "break case catch continue do else finally for goto if return switch throw try \
                 while",
            ),
            words(
                Type,
                "boolean byte char def double float int long short void",
            ),
            words(BuiltIn, JAVA_CLASSES),
            rule("\"\"\"", String).enter("text"),
            rule("'''", String).enter("raw text"),
            rule("\"", String).enter("string"),
            rule("'", String).enter("raw string"),
            rule(r"\$/", String).enter("dollar string"),
            rule(r"\b0[xX][0-9a-fA-F_]+[lLgG]?", BaseN),
            rule(r"\b0[bB][01_]+[lLgG]?", BaseN),
            rule(r"\b0[0-7_]+[lLgG]?\b", BaseN),
            rule(
                r"\b\d[\d_]*(?:\.[\d_]*(?:[eE][-+]?\d+)?[fFdDgG]?|[eE][-+]?\d+[fFdDgG]?|[fFdDgG])",
                Float,
            ),
            rule(r"\.\d[\d_]*(?:[eE][-+]?\d+)?[fFdDgG]?", Float),
            rule(r"\b\d[\d_]*[lL]?", Number),
            rule(r"\b([\pL_]\w*)\s*\(", Function),
            rule(r"(\.)([\pL_]\w*)\s*\{", Operator).enter("method with a closure"),
            rule(r"[-!%&()*+,./:;<=>?\[\]^{|}~]", Operator).enter("operand"),
        ],
    ),
    context(
        "method with a closure",
        Normal,
        &[rule(r"\w+", Function).leave()],
    ),
    // After an operator, a slash starts a string.
    context(
        "operand",
        Normal,
        &[
            rule(r"\s+", Normal),
            rule("(/)(?:[^/]|$)", String).swap("slashes"),
        ],
    )
    .otherwise(Go::Leave(1)),
    context(
        "slashes",
        String,
        &[
            rule(r"\\/", String),
            rule("/", String).leave(),
            include("in strings"),
        ],
    ),
    context("dollar string", String, &[rule(r"/\$", String).leave()]),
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
        "raw string",
        String,
        &[include("escapes"), rule("'", String).leave()],
    )
    .line_end(Go::Leave(1)),
    context(
        "raw text",
        String,
        &[rule("'''", String).leave(), include("escapes")],
    ),
    context(
        "escapes",
        String,
        &[
            rule(r#"\\(?:[btnfr'"\\]|u[0-9a-fA-F]{4})"#, SpecialChar),
            rule(r"\\.?", Error),
        ],
    ),
    context(
        "in strings",
        String,
        &[
            include("escapes"),
            rule(r"\$\{", SpecialString).enter("substitution"),
            rule(r"\$[\pL_]\w*", SpecialString).enter("path"),
            rule(r"\$", SpecialString),
        ],
    ),
    context(
        "path",
        Normal,
        &[rule(r"(\.)[\pL_]", Operator), rule(r"\w+", SpecialString)],
    )
    .otherwise(Go::Leave(1)),
    context(
        "substitution",
        Normal,
        &[rule(r"\}", SpecialString).leave(), include("code")],
    ),
    line_comment("line comment"),
    block_comment("comment", &[rule(r"\*/", Comment).leave()]),
]);

pub(super) static DART: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            embed(doxygen::block_length, doxygen::whole),
            embed(doxygen::lines_length, doxygen::lines),
            rule("//", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
            words(
                Keyword,
                "@deprecated @override @pragma AbstractClassInstantiationError ArgumentError \
                 AssertionError CastError ConcurrentModificationError CyclicInitializationError \
                 Error Exception FallThroughError FormatException Function IndexError \
                 IntegerDivisionByZeroException NoSuchMethodError NullThrownError \
                 OutOfMemoryError RangeError StackOverflowError StateError TypeError \
                 UnimplementedError UnsupportedError abstract as assert class covariant deferred \
                 enum export extends extension external factory get hide implements import in \
                 interface is library mixin new on operator part return set show super sync this \
                 typedef with yield",
            ),
            words(
                Type,
                "Future Iterable List Map Never Object Set Stream String bool double int var void",
            ),
            words(
                Attribute,
                "async await const dynamic final late sealed static",
            ),
            words(
                ControlFlow,
                "break case catch continue default do else finally for if rethrow switch throw \
                 try when while",
            ),
            words(Constant, "false null true"),
            rule("\"\"\"", String).enter("text"),
            rule("'''", String).enter("single text"),
            rule("\"", String).enter("string"),
            rule("'", String).enter("single string"),
            rule(r"\b\d+\.\d*(?:[eE][-+]?\d+)?", Float),
            rule(r"\B\.\d+(?:[eE][-+]?\d+)?", Float),
            rule(r"\b\d+", Number),
            rule(r"[-!%&*+,./:<=>?^{|}~]", Operator),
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
        "text",
        String,
        &[rule("\"\"\"", String).leave(), include("escapes")],
    ),
    context(
        "single text",
        String,
        &[rule("'''", String).leave(), include("escapes")],
    ),
    context(
        "escapes",
        String,
        &[rule(
            r#"\\(?:[abefnrtv"'?\\]|x[0-9a-fA-F]{2}|[0-7]{1,3})"#,
            SpecialChar,
        )],
    ),
    line_comment("line comment"),
    block_comment("comment", &[rule(r"\*/", Comment).leave()]),
]);
