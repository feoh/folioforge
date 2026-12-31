//! ColdFusion, with the scripts and style sheets in it.
use super::TokenKind::{
    Attribute, Character, Comment, ControlFlow, Extension, Function, Information, Keyword, Normal,
    Number, Preprocessor, String, Tag, Type, Variable, VerbatimString, Warning,
};
use super::table::{
    Go, Grammar, block_comment, context, include, line_comment, rule, separate, words,
};

/// The rest of a tag, up to the mark that ends it.
macro_rules! rest_of_tag {
    ($name:literal, $kind:ident, $end:expr) => {
        context(
            $name,
            $kind,
            &[
                $end,
                rule(r"\s{2,}", $kind),
                rule(r"(\s?(?-u:\b)[A-Za-z_][A-Za-z0-9_:.-]*)\s*=", Tag),
                rule("=", Normal),
                include("strings"),
            ],
        )
    };
}

pub(super) static COLDFUSION: Grammar = Grammar::new(&[
    context(
        "text",
        Normal,
        &[
            rule("<!---", Comment).enter("comment of ColdFusion"),
            rule("<!--", Comment).enter("comment of HTML"),
            rule("(?i)<cfscript", Warning).enter("start of a script of ColdFusion"),
            rule("(?i)<script", Warning).enter("start of a script"),
            rule("(?i)<style", Information).enter("start of a style sheet"),
            rule("(?i)</?cf_", Type).enter("tag of the user"),
            rule("(?i)</?cfx_", Tag).enter("extension tag"),
            rule("(?i)</?cf", Function).enter("tag of ColdFusion"),
            rule(r"(?i)</?(?:table|tbody|td|tfoot|th|thead|tr)\b", Variable).enter("table tag"),
            rule(r"(?i)(</?a)(?:\s|/?>|$)", Preprocessor).enter("link tag"),
            rule(r"(?i)(</?img)(?:\s|/?>|$)", Information).enter("image tag"),
            rule("<!?/?[A-Za-z0-9_]", Keyword).enter("tag"),
            rule("&[^;]*;?", Information),
        ],
    ),
    context(
        "strings",
        Normal,
        &[
            rule("\"[^\"]*\"", String),
            rule("'[^']*'", String),
        ],
    ),
    rest_of_tag!("tag", Keyword, rule(">", Keyword).leave()),
    rest_of_tag!("link tag", Preprocessor, rule(">", Preprocessor).leave()),
    rest_of_tag!("image tag", Information, rule(">", Information).leave()),
    rest_of_tag!("table tag", Variable, rule(">", Variable).leave()),
    rest_of_tag!("tag of ColdFusion", Function, rule(">", Function).leave()),
    rest_of_tag!("tag of the user", Type, rule(">", Type).leave()),
    rest_of_tag!("extension tag", Tag, rule(">", Tag).leave()),
    rest_of_tag!("start of a script", Warning, rule(">", Warning).swap("script")),
    rest_of_tag!(
        "start of a script of ColdFusion",
        Warning,
        rule(">", Warning).swap("script of ColdFusion")
    ),
    rest_of_tag!(
        "start of a style sheet",
        Information,
        rule(">", Information).swap("style sheet")
    ),
    context(
        "script",
        Normal,
        &[
            rule("(?i)</script>", Warning).leave(),
            words(
                ControlFlow,
                "break case catch const continue default delete do else false for function \
                 if in new return switch this throw true try typeof var void while with",
            ),
            words(
                Extension,
                "anchor applet area array boolean button checkbox date document event \
                 fileupload form frame hidden history image layer location math navigator \
                 number object option password radio regexp reset screen select string \
                 submit text textarea window",
            ),
            words(
                Function,
                "abs acos alert apply asin atan atan2 back blur call captureevents ceil \
                 charat charcodeat clearinterval cleartimeout click close compile concat \
                 confirm cos disableexternalcapture enableexternalcapture eval exec exp find \
                 floor focus forward fromcharcode getdate getday getfullyear gethours \
                 getmilliseconds getminutes getmonth getseconds getselection gettime \
                 gettimezoneoffset getutcdate getutcday getutcfullyear getutchours \
                 getutcmilliseconds getutcminutes getutcmonth getutcseconds go handleevent \
                 home indexof javaenabled join lastindexof link log match max min moveabove \
                 movebelow moveby moveto movetoabsolute open parse pop pow preference print \
                 prompt push random releaseevents reload replace resizeby resizeto reverse \
                 round routeevent scrollby scrollto search setdate setfullyear sethours \
                 setinterval setmilliseconds setminutes setmonth setseconds settime \
                 settimeout setutcdate setutcfullyear setutchours setutcmilliseconds \
                 setutcminutes setutcmonth setutcseconds shift sin slice sort splice split \
                 sqrt stop substr substring taintenabled tan tolocalestring tolowercase \
                 tosource tostring touppercase toutcstring unshift unwatch utc valueof watch \
                 write writeln",
            ),
            include("code"),
        ],
    ),
    context(
        "script of ColdFusion",
        Normal,
        &[
            rule("(?i)</cfscript>", Warning).leave(),
            words(
                ControlFlow,
                "break case catch continue default do else for function if in return switch try var while",
            ),
            words(Function, include_str!("words/coldfusion.txt")),
            include("code"),
        ],
    ),
    context(
        "code",
        Normal,
        &[
            rule("//", Comment).enter("line comment"),
            rule(r"/\*", Comment).enter("comment"),
            include("strings"),
            separate(
                r"(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?|\d+",
                Number,
            ),
            rule(r"[()\[\]{}=+*/-]", Keyword),
        ],
    ),
    context(
        "style sheet",
        Character,
        &[
            rule("(?i)</style>", Information).leave(),
            rule(r"/\*", Comment).enter("comment"),
            rule(r"\{", Keyword).enter("properties"),
        ],
    ),
    context(
        "properties",
        Attribute,
        &[
            rule(r"/\*", Comment).enter("comment"),
            rule(r"\}", Keyword).leave(),
            rule(":", Normal).enter("value"),
        ],
    ),
    context(
        "value",
        VerbatimString,
        &[
            rule(";", Normal).leave(),
            rule(",", Normal),
            include("strings"),
            rule("#[0-9A-Fa-f]{3}(?:[0-9A-Fa-f]{3})?", Number),
            rule(r"-\d+", VerbatimString),
            separate(r"\d+\.\d*|\.\d+|\d+", Number),
        ],
    )
    .line_end(Go::Leave(1)),
    block_comment("comment of ColdFusion", &[rule("--->", Comment).leave()]),
    block_comment("comment of HTML", &[rule("-->", Comment).leave()]),
    block_comment("comment", &[rule(r"\*/", Comment).leave()]),
    line_comment("line comment"),
])
.ignores_case();
