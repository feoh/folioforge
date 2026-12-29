//! Visual Basic.
use super::TokenKind::{Comment, Keyword, Normal, SpecialChar, String, Tag, Type};
use super::table::{Go, Grammar, context, first, line_comment, rule, words};

pub(super) static MONOBASIC: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("'", Comment).enter("line comment"),
            first(r"(?i)#\s*(?:Region|If|End\s+(?:Region|If))\b.*", Tag),
            rule(
                r"(?i)\bEnd\s+(?:Class|Enum|Function|Get|If|Interface|Module|Namespace|Property|Select|Set|Structure|Sub|Try|While)\b",
                Keyword,
            ),
            rule(r"(?i)\bExit\s+(?:Function|Sub)\b|\bSub\s+New\b|\bSelect\s+Case\s+\w+", Keyword),
            rule(r"(?i)\bDo\s+While(?:\s+|$)", Keyword),
            rule(
                r"(?i)\b(?:Class|Do|Enum|For|If|Interface|Loop|Module|Namespace|Next|Property|Structure|Sub|While)\s+",
                Keyword,
            ),
            rule(r"(?i)\b(Function\s+)\w", Keyword),
            rule(r"(?i)\b((?:Function|If|Set|Get))(?:$|\s)", Keyword),
            words(
                Keyword,
                "AddHandler And AndAlso As ByRef ByVal Call Catch Class Const Declare Default \
                 Delegate Dim Do Else Enum Error Event Explicit False For Friend GoTo Imports \
                 Inherits Interface Loop Me Module MustInherit MustOverride MyBase MyClass \
                 Namespace New Next Not NotInheritable NotOverridable Nothing On Option Optional \
                 Or OrElse Overloads Overrides ParamArray Private Property Protected Public \
                 RaiseEvent ReDim ReadOnly Resume Return Shadows Shared Step Strict Structure Sub \
                 Then Throw To True Try When While WithEvents WriteOnly Xor",
            ),
            words(
                Type,
                "Boolean Byte Char Date Decimal Double Exception Int32 Integer Long Object \
                 Single String",
            ),
            rule("\"", String).enter("string"),
        ],
    ),
    context(
        "string",
        String,
        &[
            rule(r#"\\[abefnrtv'?\\]"#, SpecialChar),
            rule("\"", String).leave(),
        ],
    )
    .line_end(Go::Leave(1)),
    line_comment("line comment"),
])
.ignores_case();
