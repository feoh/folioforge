//! Languages for numbers: Julia, MATLAB, Octave and Scilab.
use super::TokenKind::{
    BaseN, BuiltIn, Character, Comment, Constant, ControlFlow, Error, Float, Function, Import,
    Keyword, Normal, Number, Operator, Preprocessor, SpecialChar, SpecialString, String, Type,
    Variable,
};
use super::table::{
    Go, Grammar, block_comment, context, include, line_comment, rule, separate, words,
};

pub(super) static JULIA: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            include("comments"),
            words(ControlFlow, "begin do for if try while").enter("control block"),
            words(ControlFlow, "break continue return"),
            include("values"),
        ],
    ),
    context(
        "control block",
        Normal,
        &[
            words(ControlFlow, "end").leave(),
            words(ControlFlow, "catch else elseif finally"),
            include("code"),
        ],
    ),
    context(
        "index",
        Normal,
        &[
            rule(r"\]", Normal).leave(),
            include("comments"),
            include("values"),
        ],
    ),
    context(
        "comments",
        Normal,
        &[
            rule("#=", Comment).enter("comment"),
            rule("#", Comment).enter("line comment"),
        ],
    ),
    context(
        "values",
        Normal,
        &[
            rule(
                r"\b(?:abstract|primitive)\s+type\b|\bmutable\s+struct\b",
                Keyword,
            ),
            words(
                Keyword,
                "abstract ans baremodule bitstype ccall const end export function global in let \
                 local macro module new quote struct type where",
            ),
            words(Import, "import using").enter("modules"),
            words(
                Constant,
                "ARGS C_NULL ENV Inf Inf16 Inf32 LOAD_PATH NaN NaN16 NaN32 PROGRAM_FILE VERSION e \
                 false im missing nothing pi stderr stdin stdout true undef",
            ),
            rule("\"\"\"", String).enter("text"),
            rule("raw\"[^\"]*\"", String),
            rule("[bsv]?\"", String).enter("string"),
            rule("r\"\"\"", String).enter("pattern text"),
            rule("r\"", String).enter("pattern"),
            rule("`", SpecialString).enter("command"),
            rule(r"\b0x[0-9a-fA-F_]+|\b0b[01_]+|\b0o[0-7_]+", BaseN),
            rule(
                r"\b\d[\d_]*(?:\.\d[\d_]*)?(?:[eEf][-+]?\d+)?(?:im\b)?",
                Float,
            ),
            rule(r"\.\d+(?:[eEf][-+]?\d+)?(?:im\b)?", Float),
            rule(r"([\pL_]\w*!?)\{[^{}()]*\}\(", Function).enter("type arguments"),
            // Many operators count as part of the name of a function.
            rule(
                r"([a-zA-Z_+*<>\\÷~-][a-zA-Z0-9_!+*<>\\÷~-]{0,60})\.?\(",
                Function,
            ),
            rule(r"\b([\pL_]\w*!?)\.?\(", Function),
            words(
                Type,
                "ASCIIString AbstractArray AbstractDict AbstractFloat AbstractMatrix \
                 AbstractRange AbstractSet AbstractString AbstractUnitRange AbstractVector Any \
                 ArgumentError Array AssertionError BigFloat BigInt BitArray BitMatrix BitVector \
                 Bool BoundsError Cchar Cdouble Cfloat Char Cint Clong Colon Complex ComplexF64 \
                 Condition Csize_t Cstring Cuint Dict DimensionMismatch DivideError DomainError \
                 EOFError Enum ErrorException Exception Expr Float16 Float32 Float64 Function IO \
                 IOBuffer IOStream InexactError Int Int128 Int16 Int32 Int64 Int8 Integer \
                 InterruptException Irrational KeyError LoadError Matrix MethodError Missing \
                 NTuple NamedTuple Nothing Number ObjectIdDict OrdinalRange OutOfMemoryError \
                 OverflowError Pair Ptr Range Rational Real Ref Regex RegexMatch Set Signed \
                 SparseMatrixCSC StackOverflowError StepRange String SubArray SubString Symbol \
                 SystemError Task Tuple Type TypeError UInt UInt128 UInt16 UInt32 UInt64 UInt8 \
                 UTF8String UndefRefError UndefVarError Union UnionAll UnitRange Unsigned Val \
                 Vararg VecOrMat Vector VersionNumber Void WeakKeyDict WeakRef",
            ),
            words(
                BuiltIn,
                "Base Core Dates LinearAlgebra Main Pkg Printf Random Statistics Test",
            ),
            rule(r"@[\pL_]\w*", Preprocessor),
            rule("::|<:", Operator).enter("type"),
            rule(r"([\pL_]\w*!?)'", Normal).enter("transpose"),
            rule(r"[\pL_]\w*!?", Normal),
            rule("'", Character).enter("character"),
            rule(r"\[", Normal).enter("index"),
            rule(
                r"\.{2,3}|\.[-+*/\\^=<>&|!%÷]|[-+*/\\^=<>&|%:~$÷∈∉≤≥≠≈≡∘√∪∩⊆⊻]",
                Operator,
            ),
            rule("(!)=", Operator),
        ],
    ),
    context("transpose", Normal, &[rule("'+", Operator).leave()]),
    context(
        "type",
        Type,
        &[rule(r"\s*[\pL_][\w.]*", Type).swap("type parameters")],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context(
        "type parameters",
        Type,
        &[
            rule(r"\{", Type).enter("in type parameters"),
            rule(r"\s+", Type).leave(),
            rule("=", Normal).leave(),
        ],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context(
        "in type parameters",
        Type,
        &[
            rule(r"\{", Type).enter("in type parameters"),
            rule(r"\}", Type).leave(),
        ],
    ),
    context(
        "type arguments",
        Type,
        &[rule(r"\{[^{}()]*\}", Type).leave()],
    ),
    context(
        "modules",
        Normal,
        &[
            rule("#", Comment).enter("line comment"),
            rule(r"[\pL_.][\w.]*", BuiltIn),
            rule(":", Normal).leave(),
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
        &[
            rule(r"\\\$", String),
            rule(r#"\\[abefnrtv"'?\\]"#, SpecialChar),
            rule(r"\$", SpecialChar).enter("substitution"),
        ],
    ),
    context(
        "substitution",
        Normal,
        &[
            rule(r"\(", Normal).swap("substituted expression"),
            rule(r"[\pL_]\w*", Normal).leave(),
        ],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context(
        "substituted expression",
        Normal,
        &[
            rule(r"\)", Normal).leave(),
            rule(r"([\pL_]\w*!?)\(", Function).enter("arguments"),
            rule(r"\(", Normal).enter("substituted expression"),
            include("code"),
        ],
    ),
    context(
        "arguments",
        Normal,
        &[rule(r"\(", Normal).swap("substituted expression")],
    ),
    context(
        "pattern",
        String,
        &[include("in patterns"), rule("\"[a-z]*", String).leave()],
    ),
    context(
        "pattern text",
        String,
        &[rule("\"\"\"[a-z]*", String).leave(), include("in patterns")],
    ),
    context("in patterns", String, &[rule(r"\\.[+*?]?", SpecialChar)]),
    context(
        "command",
        SpecialString,
        &[rule("`", SpecialString).leave()],
    ),
    context(
        "character",
        Character,
        &[rule(r"\\.", Character), rule("'", Character).leave()],
    )
    .line_end(Go::Leave(1)),
    line_comment("line comment"),
    block_comment("comment", &[rule("=#", Comment).leave()]),
]);

pub(super) static MATLAB: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("%", Comment).enter("line comment"),
            rule("^!.*", BaseN),
            words(
                Keyword,
                "break case catch classdef continue else elseif end events for function global \
                 if methods otherwise parfor persistent properties return switch try while",
            )
            .enter("operand"),
            rule("'(?:[^']|'')*'", SpecialString),
            rule("\"(?:[^\"]|\"\")*\"", String),
            rule("['\"].*", Error),
            include("numbers"),
            rule(r"[\pL_]\w*", Variable).enter("operand"),
            rule(r"[)\]}]", Normal).enter("operand"),
            rule("@", Operator),
            include("operators"),
        ],
    ),
    context(
        "numbers",
        Normal,
        &[
            rule(r"\b\d+(?:\.\d+)?(?:[eE][-+]?\d+)?[ij]?", Float).enter("operand"),
            rule(r"\.\d+(?:[eE][-+]?\d+)?[ij]?", Float).enter("operand"),
        ],
    ),
    context(
        "operators",
        Normal,
        &[rule(r"\.\.\.|\.[*/^]|[-+*/\\^=<>&|~,;:]", Operator)],
    ),
    context("operand", Normal, &[rule(r"\.?'+", Operator).leave()])
        .otherwise(Go::Leave(1))
        .line_end(Go::Leave(1)),
    line_comment("line comment"),
]);

pub(super) static OCTAVE: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("[%#]", Comment).enter("line comment"),
            words(
                ControlFlow,
                "break case catch classdef continue do else elseif end end_try_catch \
                 end_unwind_protect endclassdef endenumeration endevents endfor endfunction endif \
                 endmethods endparfor endproperties endswitch endwhile enumeration events for \
                 function global if methods otherwise parfor persistent properties return static \
                 switch try until unwind_protect unwind_protect_cleanup varargin varargout while",
            )
            .enter("operand"),
            words(
                BuiltIn,
                "I Inf J NA NaN cd clear diary e eps exit format load more pi realmax realmin \
                 rmdir save who whos",
            )
            .enter("operand"),
            words(Function, include_str!("words/octave.txt")).enter("operand"),
            rule("'(?:[^']|'')*'", String),
            rule("\"(?:[^\"\\\\]|\\\\.|\"\")*\"", String),
            rule("['\"].*", Character),
            include("numbers"),
            rule(r"[\pL_]\w*", Normal).enter("operand"),
            rule(r"[)\]}]", Normal).enter("operand"),
            rule("!", Operator),
            include("operators"),
        ],
    ),
    context(
        "numbers",
        Normal,
        &[
            rule(r"\b\d+(?:\.\d+)?(?:[eE][-+]?\d+)?[ij]?", Float).enter("operand"),
            rule(r"\.\d+(?:[eE][-+]?\d+)?[ij]?", Float).enter("operand"),
        ],
    ),
    context(
        "operators",
        Normal,
        &[rule(r"\.\.\.|\.[*/^]|[-+*/\\^=<>&|~,;:]", Operator)],
    ),
    context("operand", Normal, &[rule(r"\.?'+", Operator).leave()])
        .otherwise(Go::Leave(1))
        .line_end(Go::Leave(1)),
    line_comment("line comment"),
]);

pub(super) static SCILAB: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("//", Comment).enter("line comment"),
            rule("\"[^\"]*\"", String),
            words(Function, include_str!("words/scilab.txt")),
            separate(r"(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?", Float),
            separate(r"\d+", Number),
        ],
    ),
    line_comment("line comment"),
])
.separators("!&()*+,-./:;<=>?[\\]^{|}~");
