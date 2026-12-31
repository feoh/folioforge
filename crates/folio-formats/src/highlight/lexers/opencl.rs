//! OpenCL C.
use super::TokenKind::{
    BaseN, Character, Comment, Error, Float, Keyword, Normal, Number, Operator, RegionMarker,
    String, Tag, Type,
};
use super::doxygen;
use super::table::{
    Go, Grammar, block_comment, context, embed, first, include, line_comment, rule, separate, words,
};

pub(super) static OPENCL: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            first(r"#\s*if\s+0\s*$", Tag).enter("code that is off"),
            first(r"(#\s*if(?:def|ndef)?)\s+\S", Tag).enter("directive"),
            first(r"#\s*define", Tag).enter("macro"),
            first(
                r"#\s*(?:elif|else|endif|error|include|line|pragma|undef|warning|\d)",
                Tag,
            )
            .enter("directive"),
            first("#", Error).enter("unknown directive"),
            first("//(?:BEGIN|END).*", RegionMarker),
            embed(doxygen::block_length, doxygen::whole),
            embed(doxygen::lines_length, doxygen::lines),
            include("comments"),
            words(
                Keyword,
                "__constant __global __kernel __local __private __read_only __write_only break \
                 case constant continue default do else enum for global goto if inline kernel \
                 local private read_only return sizeof struct switch typedef union while \
                 write_only",
            ),
            words(
                Type,
                "bool char char16 char2 char3 char4 char8 const double double16 double2 double3 \
                 double4 double8 event_t float float16 float2 float3 float4 float8 half half16 \
                 half2 half3 half4 half8 image1d_t image2d_t image3d_t int int16 int2 int3 int4 \
                 int8 long long16 long2 long3 long4 long8 restrict sampler_t short short16 \
                 short2 short3 short4 short8 signed static uchar uchar16 uchar2 uchar3 uchar4 \
                 uchar8 uint uint16 uint2 uint3 uint4 uint8 ulong ulong16 ulong2 ulong3 ulong4 \
                 ulong8 unsigned ushort ushort16 ushort2 ushort3 ushort4 ushort8 void volatile",
            ),
            rule("\"", String).enter("string"),
            rule(
                r#"'(?:\\(?:[abefnrtv"'?\\]|x[0-9a-fA-F]+|0[0-7]*)|[^'\\])'"#,
                Character,
            ),
            separate(r"(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?[fFhH]?", Float),
            separate(r"0[xX][0-9a-fA-F]+", BaseN),
            separate(r"0[0-7]+", BaseN),
            separate(r"\d+(?i:ull|ul|u|llu|lu|ll|l)?", Number),
            rule(r"[!%&()*+,./:;<=>?\[\]^{|}~-]", Operator),
        ],
    ),
    context(
        "string",
        String,
        &[
            rule(r#"\\(?:[abefnrtv"'?\\]|x[0-9a-fA-F]+|0[0-7]*)"#, Character),
            rule(r"\\$", String).joins_lines(),
            rule("\"", String).leave(),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "comments",
        Normal,
        &[
            rule("//", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
        ],
    ),
    context(
        "directive",
        Tag,
        &[include("comments"), rule(r"\\$", Tag).joins_lines()],
    )
    .line_end(Go::Leave(1)),
    context("macro", Tag, &[rule(r"\\$", Tag).joins_lines()]).line_end(Go::Leave(1)),
    context("unknown directive", Error, &[]).line_end(Go::Leave(1)),
    block_comment(
        "code that is off",
        &[
            first(r"#\s*if", Comment).enter("inner condition"),
            first(r"#\s*(?:elif|else|endif)", Tag).leave(),
            rule("\"", String).enter("string"),
            rule(r"/\*", Comment).enter("comment"),
        ],
    ),
    block_comment(
        "inner condition",
        &[
            first(r"#\s*if", Comment).enter("inner condition"),
            first(r"#\s*endif", Comment).leave(),
            rule("\"", String).enter("string"),
            rule(r"/\*", Comment).enter("comment"),
        ],
    ),
    line_comment("line comment").rules(&[rule(r"\\$", Comment).joins_lines()]),
    block_comment("comment", &[rule(r"\*/", Comment).leave()]),
])
.separators("!%&'()*+,-./:;<=>?[\\]^{|}~");
