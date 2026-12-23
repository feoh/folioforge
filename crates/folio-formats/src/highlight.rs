//! Bounded language-aware code tokenization shared by native writers.

use folio_core::model::Attr;
use quick_xml::Reader as XmlReader;
use quick_xml::events::Event;
use std::sync::OnceLock;
use two_face::re_exports::syntect::parsing::{
    ParseState, Scope, ScopeRepository, ScopeStack, SyntaxSet,
};

mod lexers;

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
    Alert,
    BaseN,
    BuiltIn,
    Error,
    Extension,
    Float,
    Import,
    Other,
    SpecialChar,
    SpecialString,
    Variable,
    VerbatimString,
    /// A tag or command inside a comment.
    Annotation,
    /// A name that such a tag refers to.
    CommentVariable,
    Documentation,
    Information,
    Warning,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CustomSyntaxDefinition {
    pub name: String,
    pub extensions: Vec<String>,
    contexts: Vec<(String, TokenKind)>,
    patterns: Vec<SyntaxPattern>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SyntaxPattern {
    context: String,
    text: String,
    kind: TokenKind,
    transition: Option<String>,
    word_detect: bool,
}

const MAX_SYNTAX_DEFINITION_BYTES: usize = 256 * 1024;
pub const MAX_SYNTAX_DEFINITIONS: usize = 16;
const MAX_SYNTAX_PATTERNS: usize = 32;
const MAX_SYNTAX_PATTERN_BYTES: usize = 32;
const MAX_CUSTOM_CODE_BYTES: usize = 64 * 1024;

/// Parse the deliberately small, local Skylighting XML subset supported here.
pub fn parse_custom_syntax(source: &str) -> Result<CustomSyntaxDefinition, String> {
    if source.len() > MAX_SYNTAX_DEFINITION_BYTES {
        return Err("syntax definition exceeds the 262144 byte limit".into());
    }
    let mut reader = XmlReader::from_str(source);
    reader.config_mut().trim_text(true);
    reader.config_mut().expand_empty_elements = true;
    let mut root_seen = false;
    let mut highlighting_seen = false;
    let mut contexts_seen = false;
    let mut item_datas_seen = false;
    let mut parents: Vec<String> = Vec::new();
    let mut current_context: Option<String> = None;
    let mut contexts = Vec::new();
    let mut in_item_datas = false;
    let mut name = None;
    let mut extensions = Vec::new();
    let mut patterns = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                let tag = std::str::from_utf8(event.name().as_ref())
                    .map_err(|_| "syntax definition contains a non-UTF-8 element name")?
                    .to_owned();
                if !matches!(
                    tag.as_str(),
                    "language"
                        | "highlighting"
                        | "contexts"
                        | "context"
                        | "StringDetect"
                        | "WordDetect"
                        | "DetectChar"
                        | "Detect2Chars"
                        | "AnyChar"
                        | "itemDatas"
                        | "itemData"
                ) {
                    return Err(format!("unsupported Skylighting XML element <{tag}>"));
                }
                validate_syntax_parent(&tag, &parents, root_seen)?;
                let attrs = event
                    .attributes()
                    .map(|attribute| {
                        let attribute =
                            attribute.map_err(|_| "malformed syntax-definition attribute")?;
                        let key = std::str::from_utf8(attribute.key.as_ref())
                            .map_err(|_| "syntax definition contains a non-UTF-8 attribute name")?
                            .to_owned();
                        let value = attribute
                            .decoded_and_normalized_value(
                                quick_xml::XmlVersion::Implicit1_0,
                                reader.decoder(),
                            )
                            .map_err(|_| "invalid entity or attribute value in syntax definition")?
                            .into_owned();
                        Ok::<_, String>((key, value))
                    })
                    .collect::<Result<std::collections::BTreeMap<_, _>, _>>()?;
                if !root_seen {
                    if tag != "language" {
                        return Err("syntax definition root element must be language".into());
                    }
                    reject_unknown_attributes(&attrs, &["name", "extensions", "version"])?;
                    if attrs.get("version").is_some_and(|version| version != "1") {
                        return Err(
                            "only Skylighting syntax-definition version 1 is supported".into()
                        );
                    }
                    name = attrs.get("name").cloned().filter(|v| !v.is_empty());
                    extensions = attrs
                        .get("extensions")
                        .map(|value| value.split_whitespace().map(str::to_owned).collect())
                        .unwrap_or_default();
                    if extensions.is_empty()
                        || extensions.iter().any(|value| !valid_syntax_name(value))
                    {
                        return Err(
                            "syntax definition requires safe, space-separated extensions".into(),
                        );
                    }
                    root_seen = true;
                } else if tag == "highlighting" {
                    if !attrs.is_empty() || highlighting_seen {
                        return Err(
                            "syntax definitions require one attribute-free <highlighting> element"
                                .into(),
                        );
                    }
                    highlighting_seen = true;
                } else if tag == "contexts" {
                    if !attrs.is_empty() || contexts_seen {
                        return Err(
                            "syntax definitions require one attribute-free <contexts> element"
                                .into(),
                        );
                    }
                    contexts_seen = true;
                } else if tag == "context" {
                    reject_unknown_attributes(&attrs, &["name", "attribute", "lineEndContext"])?;
                    let context_name = attrs
                        .get("name")
                        .filter(|value| valid_syntax_name(value))
                        .cloned()
                        .ok_or_else(|| "context requires a safe name".to_owned())?;
                    if contexts.iter().any(|(name, _)| name == &context_name)
                        || contexts.len() >= 16
                        || attrs
                            .get("lineEndContext")
                            .is_some_and(|value| value != "#stay")
                    {
                        return Err("supported syntax definitions allow at most 16 uniquely named contexts with lineEndContext #stay".into());
                    }
                    let attribute = attrs
                        .get("attribute")
                        .map(String::as_str)
                        .unwrap_or("Normal Text");
                    let default_kind = syntax_token_kind(attribute)
                        .ok_or_else(|| format!("unsupported context attribute {attribute:?}"))?;
                    contexts.push((context_name.clone(), default_kind));
                    current_context = Some(context_name);
                } else if matches!(
                    tag.as_str(),
                    "StringDetect" | "WordDetect" | "DetectChar" | "Detect2Chars" | "AnyChar"
                ) {
                    let context = current_context
                        .clone()
                        .ok_or_else(|| format!("<{tag}> must be inside a context"))?;
                    let (pattern_texts, word_detect) = match tag.as_str() {
                        "Detect2Chars" => {
                            reject_unknown_attributes(
                                &attrs,
                                &["char", "char1", "attribute", "context"],
                            )?;
                            let first = attrs
                                .get("char")
                                .filter(|value| value.chars().count() == 1)
                                .ok_or_else(|| {
                                    "<Detect2Chars> requires a single-character char".to_owned()
                                })?;
                            let second = attrs
                                .get("char1")
                                .filter(|value| value.chars().count() == 1)
                                .ok_or_else(|| {
                                    "<Detect2Chars> requires a single-character char1".to_owned()
                                })?;
                            (vec![format!("{first}{second}")], false)
                        }
                        "AnyChar" => {
                            reject_unknown_attributes(&attrs, &["String", "attribute", "context"])?;
                            let characters = attrs
                                .get("String")
                                .filter(|value| !value.is_empty())
                                .ok_or_else(|| "<AnyChar> requires String".to_owned())?;
                            let texts = characters
                                .chars()
                                .map(|character| character.to_string())
                                .collect::<Vec<_>>();
                            (texts, false)
                        }
                        _ => {
                            let key = if tag == "DetectChar" {
                                "char"
                            } else {
                                "String"
                            };
                            reject_unknown_attributes(&attrs, &[key, "attribute", "context"])?;
                            let pattern = attrs
                                .get(key)
                                .filter(|value| !value.is_empty())
                                .cloned()
                                .ok_or_else(|| format!("<{tag}> requires {key}"))?;
                            (vec![pattern], tag == "WordDetect")
                        }
                    };
                    if pattern_texts.is_empty()
                        || pattern_texts
                            .iter()
                            .any(|pattern| pattern.len() > MAX_SYNTAX_PATTERN_BYTES)
                    {
                        return Err(
                            "syntax token patterns are empty or exceed the 32 byte limit".into(),
                        );
                    }
                    if patterns.len() + pattern_texts.len() > MAX_SYNTAX_PATTERNS {
                        return Err("syntax definition exceeds the 32 pattern limit".into());
                    }
                    let style = attrs
                        .get("attribute")
                        .map(String::as_str)
                        .unwrap_or("Normal Text");
                    let kind = syntax_token_kind(style)
                        .ok_or_else(|| format!("unsupported syntax attribute {style:?}"))?;
                    let transition = attrs.get("context").cloned();
                    if transition.as_ref().is_some_and(|value| {
                        value != "#stay" && value != "#pop" && !valid_syntax_name(value)
                    }) {
                        return Err("unsupported syntax context transition".into());
                    }
                    patterns.extend(pattern_texts.into_iter().map(|text| SyntaxPattern {
                        context: context.clone(),
                        text,
                        kind,
                        transition: transition.clone(),
                        word_detect,
                    }));
                } else if tag == "itemDatas" {
                    if !attrs.is_empty() {
                        return Err("unsupported attributes on <itemDatas>".into());
                    }
                    if item_datas_seen {
                        return Err("syntax definitions allow one <itemDatas> element".into());
                    }
                    item_datas_seen = true;
                    in_item_datas = true;
                } else if tag == "itemData" && in_item_datas {
                    reject_unknown_attributes(&attrs, &["name", "defStyleNum"])?;
                    if attrs.len() != 2 {
                        return Err("<itemData> requires name and defStyleNum".into());
                    }
                    let item_name = attrs
                        .get("name")
                        .ok_or_else(|| "<itemData> requires name".to_owned())?;
                    let expected_style = syntax_def_style(item_name)
                        .ok_or_else(|| format!("unsupported Skylighting itemData {item_name:?}"))?;
                    if attrs.get("defStyleNum").map(String::as_str) != Some(expected_style) {
                        return Err(format!(
                            "unsupported defStyleNum for itemData {item_name:?}"
                        ));
                    }
                } else {
                    return Err(format!("unsupported Skylighting XML element <{tag}>"));
                }
                parents.push(tag);
                if parents.len() > 8 {
                    return Err("syntax definition XML nesting exceeds 8 levels".into());
                }
            }
            Ok(Event::End(event)) => {
                let tag = std::str::from_utf8(event.name().as_ref())
                    .map_err(|_| "syntax definition contains a non-UTF-8 element name")?
                    .to_owned();
                let ended = parents
                    .pop()
                    .ok_or_else(|| "unexpected closing element in syntax definition".to_owned())?;
                if ended != tag {
                    return Err(format!(
                        "mismatched syntax-definition closing element </{tag}>"
                    ));
                }
                match tag.as_str() {
                    "context" => current_context = None,
                    "itemDatas" => in_item_datas = false,
                    _ => {}
                }
            }
            Ok(Event::DocType(_)) | Ok(Event::GeneralRef(_)) => {
                return Err("DTD and entity references are forbidden in syntax definitions".into());
            }
            Ok(Event::Text(text))
                if !text
                    .decode()
                    .map_err(|_| "invalid syntax-definition text")?
                    .trim()
                    .is_empty() =>
            {
                return Err("text nodes are unsupported in syntax definitions".into());
            }
            Ok(Event::Eof) => break,
            Ok(Event::Decl(_)) | Ok(Event::Comment(_)) | Ok(Event::Text(_)) => {}
            Err(_) => return Err("malformed Skylighting XML syntax definition".into()),
            _ => return Err("unsupported XML construct in syntax definition".into()),
        }
    }
    if !parents.is_empty() {
        return Err("incomplete Skylighting XML syntax definition".into());
    }
    let name = name.ok_or_else(|| "syntax definition requires a language name".to_owned())?;
    if !contexts.iter().any(|(name, _)| name == "Normal") || patterns.is_empty() {
        return Err(
            "syntax definition requires a Normal context and at least one token pattern".into(),
        );
    }
    for pattern in &patterns {
        if let Some(target) = pattern.transition.as_deref()
            && !matches!(target, "#stay" | "#pop")
            && !contexts.iter().any(|(name, _)| name == target)
        {
            return Err(format!(
                "syntax context transition targets unknown context {target:?}"
            ));
        }
    }
    patterns.sort_by_key(|pattern| std::cmp::Reverse(pattern.text.len()));
    Ok(CustomSyntaxDefinition {
        name,
        extensions,
        contexts,
        patterns,
    })
}

fn validate_syntax_parent(tag: &str, parents: &[String], root_seen: bool) -> Result<(), String> {
    let is = |expected: &[&str]| {
        parents
            .iter()
            .map(String::as_str)
            .eq(expected.iter().copied())
    };
    let valid = match tag {
        "language" => parents.is_empty() && !root_seen,
        "highlighting" => is(&["language"]),
        "contexts" | "itemDatas" => is(&["language", "highlighting"]),
        "context" => is(&["language", "highlighting", "contexts"]),
        "StringDetect" | "WordDetect" | "DetectChar" | "Detect2Chars" | "AnyChar" => {
            is(&["language", "highlighting", "contexts", "context"])
        }
        "itemData" => is(&["language", "highlighting", "itemDatas"]),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(format!(
            "<{tag}> is not allowed at this Skylighting XML path"
        ))
    }
}

fn reject_unknown_attributes(
    attrs: &std::collections::BTreeMap<String, String>,
    allowed: &[&str],
) -> Result<(), String> {
    if let Some(key) = attrs.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!("unsupported syntax-definition attribute {key:?}"));
    }
    Ok(())
}
fn valid_syntax_name(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_+-".contains(&b))
}
fn syntax_def_style(value: &str) -> Option<&'static str> {
    Some(match value {
        "Normal Text" => "dsNormal",
        "Keyword" => "dsKeyword",
        "String" => "dsString",
        "Comment" => "dsComment",
        "DecVal" => "dsDecVal",
        "BaseN" => "dsBaseN",
        "DataType" => "dsDataType",
        "Function" => "dsFunction",
        _ => return None,
    })
}
fn syntax_token_kind(value: &str) -> Option<TokenKind> {
    Some(match value {
        "Normal Text" => TokenKind::Normal,
        "Keyword" => TokenKind::Keyword,
        "String" => TokenKind::String,
        "Comment" => TokenKind::Comment,
        "DecVal" | "BaseN" => TokenKind::Number,
        "DataType" => TokenKind::Type,
        "Function" => TokenKind::Function,
        _ => return None,
    })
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
            Self::Alert => Some("al"),
            Self::Annotation => Some("an"),
            Self::CommentVariable => Some("cv"),
            Self::Documentation => Some("do"),
            Self::Information => Some("in"),
            Self::Warning => Some("wa"),
            Self::BaseN => Some("bn"),
            Self::BuiltIn => Some("bu"),
            Self::Error => Some("er"),
            Self::Extension => Some("ex"),
            Self::Float => Some("fl"),
            Self::Import => Some("im"),
            Self::Other => Some("ot"),
            Self::SpecialChar => Some("sc"),
            Self::SpecialString => Some("ss"),
            Self::Variable => Some("va"),
            Self::VerbatimString => Some("vs"),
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
            Self::Alert => "AlertTok",
            Self::Annotation => "AnnotationTok",
            Self::CommentVariable => "CommentVarTok",
            Self::Documentation => "DocumentationTok",
            Self::Information => "InformationTok",
            Self::Warning => "WarningTok",
            Self::BaseN => "BaseNTok",
            Self::BuiltIn => "BuiltInTok",
            Self::Error => "ErrorTok",
            Self::Extension => "ExtensionTok",
            Self::Float => "FloatTok",
            Self::Import => "ImportTok",
            Self::Other => "OtherTok",
            Self::SpecialChar => "SpecialCharTok",
            Self::SpecialString => "SpecialStringTok",
            Self::Variable => "VariableTok",
            Self::VerbatimString => "VerbatimStringTok",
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

/// The language Pandoc 3.14 reports for a code class, or `None` when it has no
/// highlighter for it. Generated by asking the reference for each name it lists
/// and for common aliases.
#[rustfmt::skip]
pub(crate) fn reference_language(class: &str) -> Option<&'static str> {
    Some(match class.to_ascii_lowercase().as_str() {
        "desktop" => ".desktop",
        "abc" => "abc",
        "abnf" => "abnf",
        "ada" | "adb" | "ads" => "ada",
        "agda" => "agda",
        "asciidoc" => "asciidoc",
        "asn1" => "asn.1",
        "asp" => "asp",
        "ats" => "ats",
        "awk" => "awk",
        "bash" | "sh" => "bash",
        "bib" | "bibtex" => "bibtex",
        "boo" => "boo",
        "c" | "h" => "c",
        "cs" => "c#",
        "cc" | "cpp" | "cxx" | "hpp" => "c++",
        "cabal" => "cabal",
        "changelog" => "changelog",
        "clj" | "cljs" | "clojure" => "clojure",
        "cmake" => "cmake",
        "cobol" => "cobol",
        "coffee" | "coffeescript" => "coffeescript",
        "coldfusion" => "coldfusion",
        "comments" => "comments",
        "el" | "lisp" => "common lisp",
        "context" => "context",
        "crystal" => "crystal",
        "css" => "css",
        "csv" => "csv",
        "curry" => "curry",
        "d" => "d",
        "dart" => "dart",
        "default" | "txt" => "default",
        "diff" | "patch" => "diff",
        "htm" => "django html template",
        "dockerfile" => "dockerfile",
        "dot" => "dot",
        "doxygen" => "doxygen",
        "doxygenlua" => "doxygenlua",
        "dtd" => "dtd",
        "eiffel" => "eiffel",
        "elixir" | "ex" | "exs" => "elixir",
        "elm" => "elm",
        "email" => "email",
        "erl" | "erlang" => "erlang",
        "f90" | "f95" => "fortran (free format)",
        "fs" | "fsharp" => "fsharp",
        "gap" => "gap",
        "gleam" => "gleam",
        "glsl" => "glsl",
        "s" => "gnu assembler",
        "m4" => "gnu m4",
        "go" => "go",
        "gpr" => "gprbuild",
        "graphql" => "graphql",
        "gradle" | "groovy" => "groovy",
        "haml" => "haml",
        "hamlet" => "hamlet",
        "haskell" | "hs" => "haskell",
        "haxe" => "haxe",
        "html" => "html",
        "idl" => "idl",
        "idris" => "idris",
        "ini" => "ini files",
        "asm" | "fasm" => "intel x86 (fasm)",
        "j" => "j",
        "java" => "java",
        "javadoc" => "javadoc",
        "javascript" | "js" => "javascript",
        "jsx" => "javascript react (jsx)",
        "jinja" => "jinja",
        "jira" => "jira",
        "json" => "json",
        "jsp" => "jsp",
        "jl" | "julia" => "julia",
        "k" => "k",
        "kotlin" | "kt" | "kts" => "kotlin",
        "latex" | "tex" => "latex",
        "lex" => "lex/flex",
        "lilypond" => "lilypond",
        "lhs" => "literate haskell",
        "llvm" => "llvm",
        "lua" => "lua",
        "makefile" | "mk" => "makefile",
        "markdown" | "md" => "markdown",
        "mathematica" => "mathematica",
        "m" | "matlab" => "matlab",
        "maxima" => "maxima",
        "mediawiki" => "mediawiki",
        "mermaid" => "mermaid",
        "meson" => "meson",
        "modelines" => "modelines",
        "monobasic" | "vb" => "monobasic",
        "bat" | "cmd" => "ms-dos batch",
        "mustache" => "mustache/handlebars (html)",
        "nginx" => "nginx configuration",
        "nim" => "nim",
        "ninja" => "ninja",
        "nix" => "nix",
        "noweb" => "noweb",
        "ml" | "mli" => "objective caml",
        "mm" => "objective-c++",
        "octave" => "octave",
        "odin" => "odin",
        "opencl" => "opencl",
        "pas" | "pascal" | "pp" => "pascal",
        "perl" | "pl" => "perl",
        "php" => "php",
        "pike" => "pike",
        "postscript" => "postscript",
        "powershell" | "ps1" | "psm1" => "powershell",
        "prolog" => "prolog",
        "proto" | "protobuf" => "protobuf",
        "pure" => "pure",
        "purebasic" => "purebasic",
        "purescript" => "purescript",
        "py" | "python" => "python",
        "q" => "q",
        "qml" => "qml",
        "quarto" => "quarto",
        "r" => "r script",
        "racket" | "rkt" => "racket",
        "raku" => "raku",
        "rst" => "restructuredtext",
        "rtf" => "rich text format",
        "roff" => "roff",
        "rb" | "ruby" => "ruby",
        "rhtml" => "ruby/rails/rhtml",
        "rs" | "rust" => "rust",
        "sas" => "sas",
        "sass" => "sass",
        "scala" => "scala",
        "scheme" | "scm" => "scheme",
        "sci" => "scilab",
        "scss" => "scss",
        "sed" => "sed",
        "sgml" => "sgml",
        "sml" => "sml",
        "sparql" => "sparql",
        "sql" => "sql",
        "stan" => "stan",
        "stata" => "stata",
        "swift" => "swift",
        "sv" | "systemverilog" => "systemverilog",
        "tcl" => "tcl/tk",
        "tcsh" => "tcsh",
        "terraform" | "tf" => "terraform",
        "texinfo" => "texinfo",
        "textile" => "textile",
        "toml" => "toml",
        "ts" | "typescript" => "typescript",
        "typ" | "typst" => "typst",
        "v" | "verilog" => "verilog",
        "vhdl" => "vhdl",
        "vue" => "vue",
        "svg" | "xml" => "xml",
        "xslt" => "xslt",
        "xul" => "xul",
        "yaml" | "yml" => "yaml",
        "zig" => "zig",
        "zsh" => "zsh",
        ".desktop" => ".desktop",
        "as" => "actionscript 2.0",
        "a" => "ada",
        "ad" | "adoc" => "asciidoc",
        "asn" | "asn.1" => "asn.1",
        "dats" | "hats" | "sats" => "ats",
        "ebuild" | "eclass" | "exlib" => "bash",
        "ashx" | "c#" => "c#",
        "c++" | "ccm" | "cppm" | "cxxm" | "h++" | "hcc" | "hh" | "hxx" | "inl" | "ixx" | "moc" | "mpp" | "pde" => "c++",
        "cljc" => "clojure",
        "cbl" | "cob" | "copy" | "cpy" | "lst" | "pco" | "scb" | "sqb" => "cobol",
        "coco" | "cson" => "coffeescript",
        "cfc" | "cfm" | "cfml" | "dbm" => "coldfusion",
        "cl" | "lsp" => "common lisp",
        "ctx" | "mkiv" | "mklx" | "mkvi" | "mkxl" => "context",
        "cr" => "crystal",
        "di" => "d",
        "rej" => "diff",
        "dox" => "doxygen",
        "e" => "eiffel",
        "eex" | "elixir/eex" => "elixir/eex",
        "elixir/heex" | "heex" => "elixir/heex",
        "eml" | "emlx" | "mbox" | "mbx" => "email",
        "f" | "for" | "fpp" => "fortran (fixed format)",
        "f03" | "f08" => "fortran (free format)",
        "fsi" | "fsx" => "fsharp",
        "g" | "gd" | "gi" => "gap",
        "frag" | "geom" | "gs" | "tcs" | "tes" | "vert" | "vs" => "glsl",
        "gprbuild" => "gprbuild",
        "gvy" => "groovy",
        "chs" => "haskell",
        "hx" => "haxe",
        "aspx" | "shtm" => "html",
        "idr" => "idris",
        "cfg" | "pls" => "ini files",
        "inc" => "intel x86 (fasm)",
        "cu" | "cuh" | "ino" => "iso c++",
        "ijs" | "ijt" | "ijx" => "j",
        "cjs" | "mjs" => "javascript",
        "j2" => "jinja",
        "cast" | "geojson" | "gltf" | "jsonl" => "json",
        "bbx" | "cbx" | "cls" | "dtx" | "lbx" | "ltx" | "pgf" | "sty" | "tikz" => "latex",
        "flex" | "l" | "lex/flex" => "lex/flex",
        "ily" | "ly" | "lyi" => "lilypond",
        "ll" => "llvm",
        "log" => "log file (simplified)",
        "mmd" => "markdown",
        "nb" => "mathematica",
        "dem" | "mac" => "maxima",
        "metapost/metafont" | "mf" | "mp" | "mps" => "metapost/metafont",
        "def" | "mod" | "modula-2" => "modula-2",
        "i3" | "ig" | "m3" | "mg" | "modula-3" => "modula-3",
        "hbs" | "hulk" => "mustache/handlebars (html)",
        "nims" => "nim",
        "nw" | "w" => "noweb",
        "mll" => "objective caml ocamllex",
        "mly" => "objective caml ocamlyacc",
        "objective-c" => "objective-c",
        "objective-c++" => "objective-c++",
        "org" => "org mode",
        "p" => "pascal",
        "pm" => "perl",
        "ai" | "eps" | "ps" => "postscript",
        "pov" | "pov-ray" => "pov-ray",
        "psd1" => "powershell",
        "dcg" | "pro" => "prolog",
        "pb" | "pbi" => "purebasic",
        "purs" => "purescript",
        "pyi" | "pyw" | "sage" => "python",
        "qmd" => "quarto",
        "rmd" => "r markdown",
        "p6" | "pl6" | "pm6" | "pod6" => "raku",
        "rng" => "relax ng",
        "relaxng-compact" | "rnc" => "relaxng-compact",
        "restructuredtext" => "restructuredtext",
        "gemspec" | "rake" | "rjs" | "rxml" => "ruby",
        "erb" | "ruby/rails/rhtml" => "ruby/rails/rhtml",
        "sbt" => "scala",
        "meta" | "ss" => "scheme",
        "sce" | "scilab" => "scilab",
        "rq" => "sparql",
        "ddl" => "sql",
        "ado" | "do" | "doh" => "stata",
        "svh" => "systemverilog",
        "tcl/tk" | "tk" => "tcl/tk",
        "csh" => "tcsh",
        "tfvars" => "terraform",
        "texi" => "texinfo",
        "tla" | "tla+" => "tla+",
        "cf" | "cnf" | "conf" | "rc" => "toml",
        "1" | "1m" | "2" | "3" | "3x" | "4" | "5" | "6" | "7" | "8" | "tmac" => "troff mandoc",
        "cts" | "mts" => "typescript",
        "vl" => "verilog",
        "vhd" => "vhdl",
        "brd" | "dae" | "daml" | "docbook" | "fb2" | "kcfg" | "page" | "qrc" | "rdf" | "rss" | "sch" | "ui" | "wsdl" | "xbel" | "xsd" | "xspf" => "xml",
        "xsl" => "xslt",
        "xbl" => "xul",
        "y" | "y++" | "yacc/bison" | "ypp" | "yy" => "yacc/bison",
        "ksy" => "yaml",
        _ => return None,
    })
}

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
        ("AlertTok", "FF0000", true),
        ("BaseNTok", number, false),
        ("BuiltInTok", keyword, false),
        ("ErrorTok", "FF0000", true),
        ("ExtensionTok", function, false),
        ("FloatTok", number, false),
        ("ImportTok", keyword, true),
        ("SpecialCharTok", string, false),
        ("SpecialStringTok", string, false),
        ("VariableTok", function, false),
        ("VerbatimStringTok", string, false),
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
pub fn tokenize_custom(
    definition: &CustomSyntaxDefinition,
    language: &str,
    source: &str,
) -> Result<Option<Vec<Token>>, String> {
    if !definition
        .extensions
        .iter()
        .any(|extension| extension.eq_ignore_ascii_case(language))
    {
        return Ok(None);
    }
    if source.len() > MAX_CUSTOM_CODE_BYTES {
        return Err(format!(
            "code block exceeds the {} byte custom syntax limit",
            MAX_CUSTOM_CODE_BYTES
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
    let mut tokens = Vec::new();
    let mut offset = 0;
    let mut current_context = "Normal".to_owned();
    while offset < source.len() {
        if let Some(pattern) = definition.patterns.iter().find(|pattern| {
            pattern.context == current_context
                && source[offset..].starts_with(&pattern.text)
                && (!pattern.word_detect
                    || word_boundary_matches(source, offset, offset + pattern.text.len()))
        }) {
            push_token(&mut tokens, pattern.kind, &pattern.text);
            offset += pattern.text.len();
            if let Some(transition) = &pattern.transition {
                match transition.as_str() {
                    "#stay" => {}
                    "#pop" => current_context = "Normal".to_owned(),
                    target => {
                        if !definition.contexts.iter().any(|(name, _)| name == target) {
                            return Err(format!(
                                "syntax context transition targets unknown context {target:?}"
                            ));
                        }
                        current_context = target.to_owned();
                    }
                }
            }
        } else {
            let next = source[offset..]
                .char_indices()
                .nth(1)
                .map_or(source.len(), |(i, _)| offset + i);
            let default_kind = definition
                .contexts
                .iter()
                .find(|(name, _)| name == &current_context)
                .map_or(TokenKind::Normal, |(_, kind)| *kind);
            push_token(&mut tokens, default_kind, &source[offset..next]);
            offset = next;
        }
        if tokens.len() > MAX_CODE_TOKENS {
            return Err("code block exceeds the syntax-highlighting token limit".into());
        }
    }
    Ok(Some(tokens))
}

/// Select the first supplied definition matching the code-block language.
pub fn tokenize_custom_definitions(
    definitions: &[CustomSyntaxDefinition],
    language: &str,
    source: &str,
) -> Result<Option<Vec<Token>>, String> {
    if definitions.len() > MAX_SYNTAX_DEFINITIONS {
        return Err(format!(
            "syntax definitions exceed the {MAX_SYNTAX_DEFINITIONS} file limit"
        ));
    }
    for definition in definitions {
        if let Some(tokens) = tokenize_custom(definition, language, source)? {
            return Ok(Some(tokens));
        }
    }
    Ok(None)
}

fn word_boundary_matches(source: &str, start: usize, end: usize) -> bool {
    let is_word = |character: char| character == '_' || character.is_alphanumeric();
    !source[..start].chars().next_back().is_some_and(is_word)
        && !source[end..].chars().next().is_some_and(is_word)
}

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

    if let Some(tokens) =
        reference_language(language).and_then(|name| lexers::tokenize(name, source))
    {
        if tokens.len() > MAX_CODE_TOKENS {
            return Err("code block exceeds the syntax-highlighting token limit".into());
        }
        return Ok(Some(tokens));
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
        let kind = kind_for(&scope_stack, &repository, &text, language);
        // The space before an option is not part of it.
        let start = if kind == TokenKind::Attribute {
            text.len() - text.trim_start().len()
        } else {
            0
        };
        push_token(&mut tokens, TokenKind::Normal, &text[..start]);
        push_token(&mut tokens, kind, &text[start..]);
    }
    for token in &mut tokens {
        if token.kind == TokenKind::Number && token.text.contains('.') {
            token.kind = TokenKind::Float;
        }
    }
    if matches!(language.to_ascii_lowercase().as_str(), "haskell" | "hs") {
        join_module_names(&mut tokens);
    }
    debug_assert_eq!(
        tokens.iter().map(|token| token.text.len()).sum::<usize>(),
        source.len()
    );
    Ok(Some(tokens))
}

/// Haskell constructors and types look alike, and a dotted name is one token.
fn join_module_names(tokens: &mut Vec<Token>) {
    let mut joined: Vec<Token> = Vec::with_capacity(tokens.len());
    for mut token in tokens.drain(..) {
        if token.kind == TokenKind::Constant {
            token.kind = TokenKind::Type;
            if let [.., name, dot] = joined.as_mut_slice()
                && name.kind == TokenKind::Type
                && dot.text == "."
            {
                name.text.push('.');
                name.text.push_str(&token.text);
                joined.pop();
                continue;
            }
        }
        joined.push(token);
    }
    *tokens = joined;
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
    let is_python = matches!(
        language.to_ascii_lowercase().as_str(),
        "python" | "py" | "python3"
    );
    if is_python && text.chars().all(|ch| "()[]{},".contains(ch)) {
        return TokenKind::Normal;
    }
    if is_python {
        if contains("constant.character.escape") {
            return TokenKind::Character;
        }
        if contains("support.function.builtin") {
            return TokenKind::BuiltIn;
        }
    }
    if matches!(
        language.to_ascii_lowercase().as_str(),
        "bash" | "sh" | "zsh" | "shell"
    ) {
        if contains("variable.parameter.option") {
            return TokenKind::Attribute;
        }
        if contains("support.function") {
            return TokenKind::BuiltIn;
        }
        if contains("variable.function") {
            return TokenKind::Extension;
        }
    }

    if matches!(
        language.to_ascii_lowercase().as_str(),
        "c" | "h" | "cpp" | "c++" | "java"
    ) && contains("storage.type")
    {
        return TokenKind::Type;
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
    use super::{
        TokenKind, parse_custom_syntax, start_line, tokenize, tokenize_custom,
        tokenize_custom_definitions,
    };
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
    fn custom_skylighting_subset_is_bounded_and_tokenizes_contexts() {
        let source = include_str!("../tests/compat/highlighting/mini.syntax");
        let definition = parse_custom_syntax(source).unwrap();
        let tokens = tokenize_custom(&definition, "mini", "let \"glow\"")
            .unwrap()
            .unwrap();
        assert_eq!(
            tokens
                .iter()
                .map(|token| token.text.as_str())
                .collect::<String>(),
            "let \"glow\""
        );
        assert!(
            tokens
                .iter()
                .any(|token| token.kind == TokenKind::Keyword && token.text == "let")
        );
        assert!(
            tokens
                .iter()
                .any(|token| token.kind == TokenKind::String && token.text == "\"glow\"")
        );
        assert!(
            tokenize_custom(&definition, "unknown", "plain")
                .unwrap()
                .is_none()
        );
        let compact = "<language name='Mini' extensions='mini'><highlighting><contexts><context name='Normal'><StringDetect String='x' attribute='Keyword'/></context></contexts></highlighting></language>";
        assert!(parse_custom_syntax(compact).is_ok());
    }

    #[test]
    fn repeated_custom_definitions_select_the_first_matching_language() {
        let mini =
            parse_custom_syntax(include_str!("../tests/compat/highlighting/mini.syntax")).unwrap();
        let other =
            parse_custom_syntax(include_str!("../tests/compat/highlighting/other.syntax")).unwrap();
        let definitions = [mini.clone(), mini, other];
        let tokens = tokenize_custom_definitions(&definitions, "other", "go")
            .unwrap()
            .unwrap();
        assert_eq!(
            tokens
                .iter()
                .map(|token| token.text.as_str())
                .collect::<String>(),
            "go"
        );
        assert!(
            tokens
                .iter()
                .any(|token| token.kind == TokenKind::Keyword && token.text == "go")
        );
        let too_many = vec![definitions[0].clone(); super::MAX_SYNTAX_DEFINITIONS + 1];
        assert!(
            tokenize_custom_definitions(&too_many, "mini", "let")
                .unwrap_err()
                .contains("16 file limit")
        );
    }

    #[test]
    fn word_detect_uses_unicode_word_boundaries() {
        let definition = parse_custom_syntax(include_str!(
            "../tests/compat/highlighting/wordprobe.syntax"
        ))
        .unwrap();
        let source = "letter let let1 1let _let cafélet";
        let tokens = tokenize_custom(&definition, "wordprobe", source)
            .unwrap()
            .unwrap();
        assert_eq!(
            tokens
                .iter()
                .map(|token| token.text.as_str())
                .collect::<String>(),
            source
        );
        let keywords = tokens
            .iter()
            .filter(|token| token.kind == TokenKind::Keyword)
            .map(|token| token.text.as_str())
            .collect::<Vec<_>>();
        assert_eq!(keywords, ["let"]);
    }

    #[test]
    fn literal_character_patterns_preserve_source_and_styles() {
        let definition =
            parse_custom_syntax(include_str!("../tests/compat/highlighting/patterns.syntax"))
                .unwrap();
        let source = "+a -b :: c";
        let tokens = tokenize_custom(&definition, "patterns", source)
            .unwrap()
            .unwrap();
        assert_eq!(
            tokens
                .iter()
                .map(|token| token.text.as_str())
                .collect::<String>(),
            source
        );
        let keywords = tokens
            .iter()
            .filter(|token| token.kind == TokenKind::Keyword)
            .map(|token| token.text.as_str())
            .collect::<Vec<_>>();
        assert_eq!(keywords, ["+", "-"]);
        assert!(
            tokens
                .iter()
                .any(|token| token.kind == TokenKind::String && token.text == "::")
        );
    }

    #[test]
    fn custom_skylighting_subset_rejects_dtd_and_unsupported_rules() {
        let dtd = "<!DOCTYPE language [<!ENTITY x 'unsafe'>]><language name='Mini' extensions='mini'></language>";
        assert!(
            parse_custom_syntax(dtd)
                .unwrap_err()
                .contains("DTD and entity references are forbidden")
        );
        let unsupported = "<language name='Mini' extensions='mini'><highlighting><contexts><context name='Normal'><RegExpr String='.*' attribute='Keyword'></RegExpr></context></contexts></highlighting></language>";
        assert!(
            parse_custom_syntax(unsupported)
                .unwrap_err()
                .contains("unsupported Skylighting XML element <RegExpr>")
        );
        let misplaced_context = "<language name='Mini' extensions='mini'><context name='Normal'><StringDetect String='x' attribute='Keyword'></StringDetect></context></language>";
        assert!(
            parse_custom_syntax(misplaced_context)
                .unwrap_err()
                .contains("<context> is not allowed")
        );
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
