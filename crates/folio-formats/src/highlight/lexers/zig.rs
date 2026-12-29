//! Zig.
use super::TokenKind::{
    Attribute, BaseN, BuiltIn, Character, Comment, Constant, ControlFlow, Error, Float, Keyword,
    Normal, Number, Operator, SpecialChar, String, Type, Variable,
};
use super::table::{Go, Grammar, context, include, line_comment, rule, words};

pub(super) static ZIG: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("//", Comment).enter("line comment"),
            words(
                Keyword,
                "addrspace align and anyframe anytype asm callconv enum error export fn inline \
                 linksection noalias noinline nosuspend opaque or orelse packed pub resume \
                 struct suspend test union unreachable usingnamespace",
            ),
            words(
                Attribute,
                "allowzero async await comptime const extern threadlocal var volatile",
            ),
            words(
                ControlFlow,
                "break catch continue defer else errdefer for if return switch try while",
            ),
            words(
                Type,
                "anyerror anyopaque bool c_int c_long c_longdouble c_longlong c_short c_uint \
                 c_ulong c_ulonglong c_ushort comptime_float comptime_int f128 f16 f32 f64 f80 \
                 i128 i16 i32 i64 i8 isize noreturn type u128 u16 u32 u64 u8 usize void",
            ),
            words(Constant, "false null true undefined"),
            words(Variable, "self"),
            words(BuiltIn, include_str!("words/zig.txt")),
            rule(r"\\\\.*", String),
            rule("\"", String).enter("string"),
            rule("'", Character).enter("character"),
            rule(r"\b0x[0-9a-fA-F_]+(?:\.[0-9a-fA-F_]+)?[pP][-+]?\d+", Float),
            rule(r"\b0x[0-9a-fA-F_]+|\b0b[01_]+|\b0o[0-7_]+", BaseN),
            rule(
                r"\b\d[\d_]*(?:\.\d[\d_]*(?:[eE][-+]?\d+)?|[eE][-+]?\d+)",
                Float,
            ),
            rule(r"\b(\d[\d_]*)\.(?:[^.\d*]|$)", Number).enter("stray dot"),
            rule(r"\b\d[\d_]*", Number),
            rule(r"[-+*/%=<>!&|^~.,:?{}]", Operator),
        ],
    ),
    context("stray dot", Normal, &[rule(r"\.", Error).leave()]),
    context(
        "string",
        String,
        &[include("escapes"), rule("\"", String).leave()],
    )
    .line_end(Go::Leave(1)),
    context(
        "character",
        Character,
        &[include("escapes"), rule("'", Character).leave()],
    )
    .line_end(Go::Leave(1)),
    context(
        "escapes",
        String,
        &[
            rule(
                r#"\\(?:[nrt"'\\]|x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\})"#,
                SpecialChar,
            ),
            rule(r"\\", Error),
        ],
    ),
    line_comment("line comment"),
]);
