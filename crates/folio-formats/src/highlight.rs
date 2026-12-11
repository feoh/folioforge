//! Bounded language-aware code tokenization shared by native writers.

use folio_core::model::Attr;
use std::sync::OnceLock;
use two_face::re_exports::syntect::parsing::{
    ParseState, Scope, ScopeRepository, ScopeStack, SyntaxSet,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TokenKind {
    Normal,
    Keyword,
    ControlFlow,
    Operator,
    Number,
    String,
    Character,
    Comment,
    Preprocessor,
    Function,
    Type,
    Constant,
    Tag,
    Attribute,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub text: String,
}

impl TokenKind {
    pub fn html_class(self) -> Option<&'static str> {
        match self {
            Self::Normal => None,
            Self::Keyword => Some("kw"),
            Self::ControlFlow => Some("cf"),
            Self::Operator => Some("op"),
            Self::Number => Some("dv"),
            Self::String => Some("st"),
            Self::Character => Some("ch"),
            Self::Comment => Some("co"),
            Self::Preprocessor => Some("pp"),
            Self::Function => Some("fu"),
            Self::Type => Some("dt"),
            Self::Constant => Some("cn"),
            Self::Tag => Some("ot"),
            Self::Attribute => Some("at"),
        }
    }

    pub fn latex_macro(self) -> &'static str {
        match self {
            Self::Normal => "NormalTok",
            Self::Keyword => "KeywordTok",
            Self::ControlFlow => "ControlFlowTok",
            Self::Operator => "OperatorTok",
            Self::Number => "DecValTok",
            Self::String => "StringTok",
            Self::Character => "CharTok",
            Self::Comment => "CommentTok",
            Self::Preprocessor => "PreprocessorTok",
            Self::Function => "FunctionTok",
            Self::Type => "DataTypeTok",
            Self::Constant => "ConstantTok",
            Self::Tag => "OtherTok",
            Self::Attribute => "AttributeTok",
        }
    }
}

pub const BUILT_IN_STYLES: &[&str] = &[
    "pygments",
    "tango",
    "espresso",
    "zenburn",
    "kate",
    "monochrome",
    "breezedark",
    "haddock",
];

pub fn is_supported_style(style: &str) -> bool {
    BUILT_IN_STYLES.contains(&style)
}

pub fn start_line(attr: &Attr) -> Result<usize, String> {
    let Some((_, value)) = attr.key_values.iter().find(|(key, _)| key == "startFrom") else {
        return Ok(1);
    };
    value
        .parse::<usize>()
        .ok()
        .filter(|line| (1..=1_000_000).contains(line))
        .ok_or_else(|| "code block startFrom must be between 1 and 1000000".into())
}

pub fn html_stylesheet(style: &str) -> &'static str {
    match style {
        "pygments" => {
            ".sourceCode{overflow:auto;background:#f8f8f8;color:#000}.sourceCode .kw,.sourceCode .cf{color:#008000;font-weight:bold}.sourceCode .op{color:#666}.sourceCode .dv{color:#40a070}.sourceCode .st{color:#ba2121}.sourceCode .co{color:#408080;font-style:italic}.sourceCode .pp{color:#bc7a00}.sourceCode .fu{color:#00f}.sourceCode .dt{color:#b00040}"
        }
        "monochrome" => ".sourceCode{overflow:auto}.sourceCode span{color:inherit}",
        "espresso" => {
            ".sourceCode{overflow:auto;background:#2b2b2b;color:#e6e1dc}.sourceCode .kw,.sourceCode .cf{color:#cc7833;font-weight:bold}.sourceCode .op{color:#a9b7c6}.sourceCode .dv{color:#6897bb}.sourceCode .st{color:#6a8759}.sourceCode .co{color:#808080;font-style:italic}.sourceCode .pp{color:#9876aa}.sourceCode .fu{color:#ffc66d}.sourceCode .dt{color:#a9b7c6}"
        }
        "zenburn" => {
            ".sourceCode{overflow:auto;background:#3f3f3f;color:#dcdccc}.sourceCode .kw,.sourceCode .cf{color:#f0dfaf;font-weight:bold}.sourceCode .op{color:#dcdccc}.sourceCode .dv{color:#8cd0d3}.sourceCode .st{color:#cc9393}.sourceCode .co{color:#7f9f7f;font-style:italic}.sourceCode .pp{color:#dfaf8f}.sourceCode .fu{color:#efef8f}.sourceCode .dt{color:#dfdfbf}"
        }
        "breezedark" => {
            ".sourceCode{overflow:auto;background:#232629;color:#eff0f1}.sourceCode .kw,.sourceCode .cf{color:#c678dd;font-weight:bold}.sourceCode .op{color:#eff0f1}.sourceCode .dv{color:#f67400}.sourceCode .st{color:#f44f4f}.sourceCode .co{color:#7a7c7d;font-style:italic}.sourceCode .pp{color:#f67400}.sourceCode .fu{color:#1d99f3}.sourceCode .dt{color:#fdbc4b}"
        }
        "tango" => {
            ".sourceCode{overflow:auto;background:#f8f8f8;color:#000}.sourceCode .kw,.sourceCode .cf{color:#204a87;font-weight:bold}.sourceCode .op{color:#555753}.sourceCode .dv{color:#ad7fa8}.sourceCode .st{color:#4e9a06}.sourceCode .co{color:#8f5902;font-style:italic}.sourceCode .pp{color:#ce5c00}.sourceCode .fu{color:#0000ff}.sourceCode .dt{color:#c4a000}"
        }
        "kate" => {
            ".sourceCode{overflow:auto;background:#fff;color:#1f1c1b}.sourceCode .kw,.sourceCode .cf{color:#1f1c1b;font-weight:bold}.sourceCode .op{color:#1f1c1b}.sourceCode .dv{color:#b08000}.sourceCode .st{color:#bf0303}.sourceCode .co{color:#898887;font-style:italic}.sourceCode .pp{color:#006e28}.sourceCode .fu{color:#644a9b}.sourceCode .dt{color:#0057ae}"
        }
        "haddock" => {
            ".sourceCode{overflow:auto;background:#fff;color:#000}.sourceCode .kw,.sourceCode .cf{color:#000080;font-weight:bold}.sourceCode .op{color:#000}.sourceCode .dv{color:#008000}.sourceCode .st{color:#800000}.sourceCode .co{color:#008000;font-style:italic}.sourceCode .pp{color:#800080}.sourceCode .fu{color:#0000ff}.sourceCode .dt{color:#800080}"
        }
        _ => ".sourceCode{overflow:auto;background:#f8f8f8;color:#000}",
    }
}

pub fn latex_preamble(style: &str) -> String {
    let (keyword, operator, number, string, comment, preprocessor, function, data_type) =
        match style {
            "monochrome" => (
                "000000", "000000", "000000", "000000", "000000", "000000", "000000", "000000",
            ),
            "espresso" => (
                "CC7833", "A9B7C6", "6897BB", "6A8759", "808080", "9876AA", "FFC66D", "A9B7C6",
            ),
            "zenburn" => (
                "F0DFAF", "DCDCCC", "8CD0D3", "CC9393", "7F9F7F", "DFAF8F", "EFEF8F", "DFDFBF",
            ),
            "breezedark" => (
                "C678DD", "EFF0F1", "F67400", "F44F4F", "7A7C7D", "F67400", "1D99F3", "FDBC4B",
            ),
            "tango" => (
                "204A87", "555753", "AD7FA8", "4E9A06", "8F5902", "CE5C00", "0000FF", "C4A000",
            ),
            "kate" => (
                "1F1C1B", "1F1C1B", "B08000", "BF0303", "898887", "006E28", "644A9B", "0057AE",
            ),
            "haddock" => (
                "000080", "000000", "008000", "800000", "008000", "800080", "0000FF", "800080",
            ),
            _ => (
                "008000", "666666", "40A070", "BA2121", "408080", "BC7A00", "0000FF", "B00040",
            ),
        };
    let mut output = String::from(
        r"\usepackage{xcolor,fancyvrb}
\newenvironment{Shaded}{\begin{quote}}{\end{quote}}
\newenvironment{Highlighting}[1][]{\Verbatim[commandchars=\\\{\}]}{\endVerbatim}
",
    );
    let definitions = [
        ("KeywordTok", keyword, true),
        ("ControlFlowTok", keyword, true),
        ("OperatorTok", operator, false),
        ("DecValTok", number, false),
        ("StringTok", string, false),
        ("CharTok", string, false),
        ("CommentTok", comment, false),
        ("PreprocessorTok", preprocessor, false),
        ("FunctionTok", function, false),
        ("DataTypeTok", data_type, false),
        ("ConstantTok", data_type, false),
        ("OtherTok", data_type, false),
        ("AttributeTok", function, false),
    ];
    for (name, color, bold) in definitions {
        output.push_str(&format!(
            "\\definecolor{{{name}Color}}{{HTML}}{{{color}}}\n"
        ));
        if style == "monochrome" {
            let command = if bold { "\\textbf{#1}" } else { "#1" };
            output.push_str(&format!("\\newcommand{{\\{name}}}[1]{{{command}}}\n"));
        } else {
            let weight = if bold { "\\bfseries " } else { "" };
            output.push_str(&format!(
                "\\newcommand{{\\{name}}}[1]{{\\textcolor{{{name}Color}}{{{weight}#1}}}}\n"
            ));
        }
    }
    output.push_str("\\newcommand{\\NormalTok}[1]{#1}\n");
    output
}

const MAX_CODE_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINE_BYTES: usize = 64 * 1024;
const MAX_CODE_TOKENS: usize = 200_000;

fn syntax_set() -> &'static SyntaxSet {
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    SYNTAXES.get_or_init(two_face::syntax::extra_no_newlines)
}

/// Tokenize a supported language while preserving every source byte.
///
/// Unknown languages return `Ok(None)` so a writer can render the source
/// unchanged. Very large source blocks fail explicitly rather than spending an
/// unbounded amount of time in a syntax grammar.
pub fn tokenize(language: &str, source: &str) -> Result<Option<Vec<Token>>, String> {
    if source.len() > MAX_CODE_BYTES {
        return Err(format!(
            "code block exceeds the {} byte syntax-highlighting limit",
            MAX_CODE_BYTES
        ));
    }
    if source
        .split_inclusive('\n')
        .any(|line| line.len() > MAX_LINE_BYTES)
    {
        return Err(format!(
            "code line exceeds the {} byte syntax-highlighting limit",
            MAX_LINE_BYTES
        ));
    }

    let syntaxes = syntax_set();
    let Some(syntax) = syntaxes.find_syntax_by_token(language) else {
        return Ok(None);
    };
    let mut parser = ParseState::new(syntax);
    let mut scopes = ScopeStack::new();
    let mut raw_tokens = Vec::new();

    for line in source.split_inclusive('\n') {
        let (content, newline) = line
            .strip_suffix('\n')
            .map_or((line, ""), |content| (content, "\n"));
        let changes = parser
            .parse_line(content, syntaxes)
            .map_err(|error| format!("syntax highlighting failed: {error}"))?;
        let mut offset = 0;
        for (next, operation) in changes {
            if next < offset || next > content.len() || !content.is_char_boundary(next) {
                return Err("syntax grammar returned an invalid token boundary".into());
            }
            push_scoped_token(&mut raw_tokens, &scopes.scopes, &content[offset..next]);
            if raw_tokens.len() > MAX_CODE_TOKENS {
                return Err("code block exceeds the syntax-highlighting token limit".into());
            }
            scopes
                .apply(&operation)
                .map_err(|error| format!("syntax scope stack failed: {error}"))?;
            offset = next;
        }
        push_scoped_token(&mut raw_tokens, &scopes.scopes, &content[offset..]);
        if raw_tokens.len() > MAX_CODE_TOKENS {
            return Err("code block exceeds the syntax-highlighting token limit".into());
        }
        push_scoped_token(&mut raw_tokens, &[], newline);
        if raw_tokens.len() > MAX_CODE_TOKENS {
            return Err("code block exceeds the syntax-highlighting token limit".into());
        }
    }

    let repository = scope_repository()?;
    let mut tokens = Vec::new();
    for (scope_stack, text) in raw_tokens {
        push_token(
            &mut tokens,
            kind_for(&scope_stack, &repository, &text, language),
            &text,
        );
    }
    debug_assert_eq!(
        tokens.iter().map(|token| token.text.len()).sum::<usize>(),
        source.len()
    );
    Ok(Some(tokens))
}

fn push_scoped_token(tokens: &mut Vec<(Vec<Scope>, String)>, scopes: &[Scope], text: &str) {
    if text.is_empty() {
        return;
    }
    match tokens.last_mut() {
        Some((previous_scopes, previous_text)) if previous_scopes == scopes => {
            previous_text.push_str(text);
        }
        _ => tokens.push((scopes.to_vec(), text.to_owned())),
    }
}

fn push_token(tokens: &mut Vec<Token>, kind: TokenKind, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(previous) = tokens.last_mut().filter(|previous| previous.kind == kind) {
        previous.text.push_str(text);
    } else {
        tokens.push(Token {
            kind,
            text: text.to_owned(),
        });
    }
}

// Syntect exposes parsed scope names only through this repository; its public
// static is deprecated but remains the only API for mapping scopes to output
// token classes without depending on internal syntax structures.
#[allow(deprecated)]
fn scope_repository() -> Result<std::sync::MutexGuard<'static, ScopeRepository>, String> {
    two_face::re_exports::syntect::parsing::SCOPE_REPO
        .lock()
        .map_err(|_| "syntax scope repository is unavailable".to_owned())
}

fn kind_for(
    scopes: &[Scope],
    repository: &ScopeRepository,
    text: &str,
    language: &str,
) -> TokenKind {
    let names = scopes
        .iter()
        .map(|scope| repository.to_string(*scope))
        .collect::<Vec<_>>();
    let joined = names.join(" ");
    let contains = |needle: &str| names.iter().any(|scope| scope.starts_with(needle));
    if language.eq_ignore_ascii_case("rust")
        && text.ends_with('!')
        && text.chars().any(char::is_alphabetic)
    {
        return TokenKind::Preprocessor;
    }

    if contains("comment") {
        TokenKind::Comment
    } else if contains("string.quoted") || contains("string") {
        TokenKind::String
    } else if contains("constant.numeric") {
        TokenKind::Number
    } else if contains("constant.character") {
        TokenKind::Character
    } else if contains("meta.preprocessor") || contains("keyword.control.preprocessor") {
        TokenKind::Preprocessor
    } else if contains("keyword.control") {
        TokenKind::ControlFlow
    } else if contains("keyword.operator")
        || (contains("punctuation")
            && text
                .chars()
                .all(|character| matches!(character, '{' | '}' | '[' | ']' | ',' | ';' | '=')))
    {
        TokenKind::Operator
    } else if contains("keyword") || contains("storage") {
        TokenKind::Keyword
    } else if contains("support.function") {
        TokenKind::Function
    } else if contains("entity.name.type") || contains("storage.type") {
        TokenKind::Type
    } else if contains("constant.language") || contains("constant.other") {
        TokenKind::Constant
    } else if contains("entity.name.tag") {
        TokenKind::Tag
    } else if contains("entity.other.attribute-name") {
        TokenKind::Attribute
    } else if joined.contains("constant.numeric") {
        TokenKind::Number
    } else {
        TokenKind::Normal
    }
}

#[cfg(test)]
mod tests {
    use super::{TokenKind, start_line, tokenize};
    use folio_core::model::Attr;

    #[test]
    fn recognizes_rust_tokens_and_preserves_source() {
        let source = "fn main() {\n    let answer = 42; // note\n}\n";
        let tokens = tokenize("rust", source).unwrap().unwrap();
        assert_eq!(
            tokens
                .iter()
                .map(|token| token.text.as_str())
                .collect::<String>(),
            source
        );
        assert!(
            tokens
                .iter()
                .any(|token| token.kind == TokenKind::Keyword && token.text.contains("fn"))
        );
        assert!(
            tokens
                .iter()
                .any(|token| token.kind == TokenKind::Number && token.text == "42")
        );
        assert!(
            tokens
                .iter()
                .any(|token| token.kind == TokenKind::Comment && token.text.contains("note"))
        );
    }

    #[test]
    fn unknown_languages_are_reported_without_changing_source() {
        assert!(tokenize("not-a-language", "unchanged\n").unwrap().is_none());
    }

    #[test]
    fn code_line_starts_must_be_positive_integers() {
        assert_eq!(start_line(&Attr::empty()).unwrap(), 1);
        let invalid = Attr {
            identifier: String::new(),
            classes: vec!["numberLines".into()],
            key_values: vec![("startFrom".into(), "zero".into())],
        };
        assert!(start_line(&invalid).is_err());
        let zero = Attr {
            key_values: vec![("startFrom".into(), "0".into())],
            ..invalid
        };
        assert!(start_line(&zero).is_err());
    }

    #[test]
    fn highlighting_limits_are_enforced() {
        assert!(tokenize("rust", &"x".repeat(64 * 1024 + 1)).is_err());
        assert!(tokenize("rust", &"x".repeat(2 * 1024 * 1024 + 1)).is_err());
        let many_tokens = "//x\n".repeat(100_001);
        assert!(
            tokenize("rust", &many_tokens)
                .unwrap_err()
                .contains("token limit")
        );
    }
}
