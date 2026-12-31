//! The markup of Jira.
use super::TokenKind::{Annotation, Character, Keyword, Normal, Number, Preprocessor, String, Tag};
use super::table::{Go, Grammar, context, embed, include, lend, rule};
use super::{Lexer, TokenKind};

pub(super) static JIRA: Grammar = Grammar::new(&[
    context(
        "line",
        Normal,
        &[
            rule(r"^h[1-6]\. ", Number).enter("heading"),
            rule(r"^bq\. $", Number),
            rule(r"^bq\. ", Number).enter("quoted paragraph"),
            include("line in a panel"),
        ],
    )
    .otherwise(Go::Enter("text")),
    context(
        "line in a panel",
        Normal,
        &[
            rule("^----", Number),
            rule(r"^([*#]+|-+)\s", Number),
            rule(r"^\|\|", Number).enter("row of headings"),
            rule(r"^\|", Number).enter("row"),
        ],
    )
    .otherwise(Go::Enter("text in a panel")),
    context("heading", Keyword, &[]).line_end(Go::Leave(1)),
    // It goes on to the next empty line.
    context(
        "quoted paragraph",
        Normal,
        &[embed(paragraph_length, plain).leave()],
    ),
    context("text", Normal, &[include("marks"), include("panel")]).line_end(Go::Leave(1)),
    context(
        "panel",
        Normal,
        &[
            rule(r"\{panel\}", Number).enter("line in a panel"),
            rule(r"(\{panel:)[^}]*\}", Number).enter("settings of a panel"),
        ],
    ),
    context(
        "text in a panel",
        Normal,
        &[
            rule(r"\{panel\}", Number).go(Go::Leave(2)),
            include("marks"),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "row of headings",
        Normal,
        &[rule(r"\|\|", Number), include("marks")],
    )
    .line_end(Go::Leave(1)),
    context("row", Normal, &[rule(r"\|", Number), include("marks")]).line_end(Go::Leave(1)),
    context(
        "marks",
        Normal,
        &[
            rule(r"\\\\|\\$", Number),
            rule(r"\\\S", Character),
            rule("---?", Number),
            rule(
                r":[)(PD]|;\)|\((?:y|n|i|/|x|!|\+|-|\?|on|off|\*[rgby]?|flag|flagoff|[0-9])\)",
                Number,
            ),
            lend(starts_code, code),
            rule(r"\{noformat\}", Number).enter("code without tokens"),
            rule(r"\{quote\}", Number).enter("quote"),
            rule(r"(\{color:)[^}]+\}", Number).enter("color"),
            rule(r"(\*)\S[^*]+\*(?:[\s,.:;?-]|$)", Number).enter("bold"),
            rule(r"(?-u:\b)(_)\S[^_]+_(?:[\s,.:;?-]|$)", Number).enter("italic"),
            rule(r"(-)\S[^-]+-(?:[\s,.:;?]|$)", Number).enter("deleted"),
            rule(r"(\+)\S[^+]+\+(?:[\s,.:;?-]|$)", Number).enter("inserted"),
            rule(r"(\^)\S[^\^]+\^(?:[\s,.:;?-]|$)", Number).enter("raised"),
            rule(r"(~)\S[^~]+~(?:[\s,.:;?-]|$)", Number).enter("lowered"),
            rule(r"(\{\{)\S[^}]+\}\}(?:[\s,.:;-]|$)", Number).enter("monospaced"),
            rule(r"(\?\?)\S[^?]+\?\?(?:[\s,.:;-]|$)", Number).enter("citation"),
            rule(r"(\[[~#^])[^\s\]][^\]]+\]", Number).enter("target"),
            rule(r"(\[)[^\s|\]][^|\]]+\|[^\s|\]][^|\]]+\]", Number).enter("text of a link"),
            rule(r"(\[)[^\s|\]][^|\]]+\]", Number).enter("target"),
            rule(r"(!)[^\s!][^!]+!", Number).enter("image"),
        ],
    ),
    context("bold", Normal, &[rule(r"\*", Number).leave()]).line_end(Go::Leave(1)),
    context("italic", Normal, &[rule(r"_", Number).leave()]).line_end(Go::Leave(1)),
    context("deleted", Normal, &[rule(r"-", Number).leave()]).line_end(Go::Leave(1)),
    context("inserted", Normal, &[rule(r"\+", Number).leave()]).line_end(Go::Leave(1)),
    context("raised", Normal, &[rule(r"\^", Number).leave()]).line_end(Go::Leave(1)),
    context("lowered", Normal, &[rule(r"~", Number).leave()]).line_end(Go::Leave(1)),
    context("monospaced", Normal, &[rule(r"\}\}", Number).leave()]).line_end(Go::Leave(1)),
    context("citation", Normal, &[rule(r"\?\?", Number).leave()]).line_end(Go::Leave(1)),
    context("target", Preprocessor, &[rule(r"\]", Number).leave()]).line_end(Go::Leave(1)),
    context(
        "text of a link",
        Annotation,
        &[rule(r"\|", Number).swap("target")],
    ),
    context(
        "image",
        Preprocessor,
        &[
            rule("!", Number).leave(),
            rule(r"\|", Number).swap("settings of an image"),
        ],
    ),
    context(
        "settings of an image",
        Normal,
        &[
            rule("!", Number).leave(),
            rule(r"\w+", Tag),
            rule("=", Normal).enter("value for an image"),
        ],
    ),
    context(
        "value for an image",
        Normal,
        &[rule("[^,!]+", String).leave()],
    )
    .otherwise(Go::Leave(1)),
    context(
        "settings of a panel",
        Normal,
        &[
            rule(r"\}", Number).swap("line in a panel"),
            include("settings"),
        ],
    ),
    context(
        "settings",
        Normal,
        &[
            rule(r"\|", Number),
            rule(r"\w+", Tag),
            rule("=", Normal).enter("value"),
        ],
    ),
    context("value", Normal, &[rule("[^|}]+", String).leave()]).otherwise(Go::Leave(1)),
    context("color", Normal, &[rule(r"\}", Number).swap("colored")]),
    context("colored", Normal, &[rule(r"\{color\}", Number).leave()]),
    context("quote", Normal, &[rule(r"\{quote\}", Number).leave()]),
    context(
        "code without tokens",
        Normal,
        &[rule(r"\{noformat\}", Number).leave()],
    ),
]);

/// How Jira names the languages that it knows, the definition that each stands for
/// and the ends of the names of files in it. Other code is taken for Java.
const LANGUAGES: &[(&str, &str, &[&str])] = &[
    ("ada", "Ada", &["ada", "adb", "ads"]),
    ("bash", "Bash", &["bash", "sh"]),
    (
        "cpp",
        "C++",
        &["c", "c++", "cc", "cpp", "cxx", "h", "hh", "hpp"],
    ),
    ("c", "C++", &[]),
    ("coldfusion", "ColdFusion", &["cfc", "cfm", "cfml"]),
    ("csharp", "C#", &["cs"]),
    ("css", "CSS", &["css"]),
    ("delphi", "Pascal", &["pas"]),
    ("diff", "Diff", &["diff", "patch"]),
    ("erlang", "Erlang", &["erl"]),
    ("groovy", "Groovy", &["groovy", "gvy"]),
    ("haskell", "Haskell", &["hs"]),
    ("html", "HTML", &["htm", "html"]),
    ("java", "Java", &["java"]),
    ("javascript", "JavaScript", &["js", "mjs"]),
    ("json", "JSON", &["json"]),
    ("lua", "Lua", &["lua"]),
    ("none", "Default", &[]),
    ("perl", "Perl", &["pl", "pm"]),
    ("php", "PHP/PHP", &["php"]),
    ("powershell", "PowerShell", &["ps1", "psd1", "psm1"]),
    ("python", "Python", &["py"]),
    ("ruby", "Ruby", &["gemspec", "rake", "rb"]),
    ("scala", "Scala", &["sbt", "scala"]),
    ("sql", "SQL", &["sql"]),
    ("swift", "Swift", &["swift"]),
    ("xml", "XML", &["xml", "xsl", "xslt"]),
    ("yaml", "YAML", &["yaml", "yml"]),
];

/// The language that the first setting of a block of code names, by its name or
/// by the name of a file in its title.
fn language(setting: &str) -> Option<&'static str> {
    let setting = setting.trim();
    let file = setting.strip_prefix("title=").and_then(|title| {
        let (stem, extension) = title.trim_start().split_once('.')?;
        let is_simple = stem
            .chars()
            .all(|character| super::is_word_character(character) || character == '-');
        is_simple.then_some(extension)
    });
    LANGUAGES
        .iter()
        .find(|(name, _, extensions)| match file {
            Some(extension) => extensions.contains(&extension),
            None => *name == setting,
        })
        .map(|(_, language, _)| *language)
}

fn paragraph_length(text: &str) -> usize {
    text.find("\n\n").unwrap_or(text.len())
}

fn plain(lexer: &mut Lexer<'_>) {
    lexer.take(TokenKind::Normal, lexer.rest().len());
}

/// The settings of the block of code at the start of the text and what follows
/// them.
fn code_parts(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("{code")?;
    match rest.strip_prefix(':') {
        Some(settings) => {
            // A search that fails must not cost the rest of a long line each time.
            let line = super::cut(settings).split('\n').next().unwrap_or_default();
            line.find('}').map(|end| settings.split_at(end))
        }
        None => rest.starts_with('}').then_some(("", rest)),
    }
}

fn starts_code(text: &str) -> bool {
    code_parts(text).is_some()
}

const CODE_END: &str = "{code}";

/// Take a block of code with its marks.
fn code(lexer: &mut Lexer<'_>) {
    let Some((settings, _)) = code_parts(lexer.rest()) else {
        return;
    };
    let first = settings.split('|').next().unwrap_or_default();
    let language = language(first);
    lexer.take(TokenKind::Number, "{code".len());
    if lexer.starts_with(":") {
        let kind = if language.is_some() {
            TokenKind::Number
        } else {
            TokenKind::Normal
        };
        lexer.take(kind, 1);
        setting(lexer, settings);
    }
    lexer.take(TokenKind::Number, 1);
    let start = lexer.position;
    let line_end = start + lexer.line_length();
    let comments = lexer.comments.clone();
    let tokens = comments.borrow_mut().code_in_jira(
        language.unwrap_or("Java"),
        lexer.source,
        start,
        line_end,
    );
    match tokens {
        Some(tokens) => {
            for token in tokens {
                lexer.take(token.kind, token.text.len());
            }
        }
        // Code that reaches a limit stays plain.
        None => {
            let end = lexer.rest().find(CODE_END);
            lexer.take(TokenKind::Normal, end.unwrap_or(lexer.rest().len()));
            lexer.take(TokenKind::Number, end.map_or(0, |_| CODE_END.len()));
        }
    }
}

/// Take settings, of which each is a name or a name with a value.
fn setting(lexer: &mut Lexer<'_>, settings: &str) {
    for (index, setting) in settings.split('|').enumerate() {
        lexer.take(TokenKind::Number, usize::from(index > 0));
        let (name, value) = match setting.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (setting, None),
        };
        let end = lexer.position + name.len();
        while lexer.position < end {
            let is_part = |character: char| character.is_ascii_alphanumeric() || character == '_';
            match lexer.peek() {
                Some(first) if first.is_ascii_digit() => {
                    lexer.take_span(TokenKind::Normal, is_part);
                }
                Some(first) if is_part(first) => lexer.take_span(TokenKind::Tag, is_part),
                _ => lexer.take_char(TokenKind::Normal),
            }
        }
        if let Some(value) = value {
            lexer.take(TokenKind::Normal, 1);
            lexer.take(TokenKind::String, value.len());
        }
    }
}
