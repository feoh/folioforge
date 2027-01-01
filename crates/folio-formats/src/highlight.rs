//! Bounded language-aware code tokenization shared by native writers.

use crate::registry::{FormatError, FormatOptions, SyntaxHighlighting};
use folio_core::model::{Attr, Block, DiagnosticCode, Document, Inline};
use folio_core::resource::ConversionContext;
use std::cell::RefCell;
use std::sync::OnceLock;
use two_face::re_exports::syntect::parsing::{
    ParseState, Scope, ScopeRepository, ScopeStack, SyntaxSet,
};

mod bundled;
pub(crate) mod css;
mod definition;
mod left_out;
mod lexers;
mod listing;
pub(crate) mod looks;
mod pattern;
pub(crate) mod preamble;
mod theme;
mod tokenizer;

pub(crate) use bundled::class_of_file;
pub use listing::{language_names, style_as_theme};
pub use theme::{HighlightTheme, parse_theme};

pub use definition::{
    CustomSyntaxDefinition, CustomSyntaxError, find_custom_syntax, parse_custom_syntax,
};
pub use tokenizer::tokenize_custom_definitions;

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
    /// The start or end of a part of the code that belongs together.
    RegionMarker,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub text: String,
}

pub const MAX_SYNTAX_DEFINITIONS: usize = 16;

/// The tokens of code in the language that one of its classes names, from the
/// syntax definitions given with the document or a built-in lexer. `None`
/// means that no class names a known language, that its definition is wrong or
/// that the code reaches a limit, of which `warn_about_definitions` tells. The
/// code is then written like code of an unknown language.
pub fn tokenize_classes<'a>(
    definitions: &[CustomSyntaxDefinition],
    classes: impl IntoIterator<Item = &'a String> + Clone,
    source: &str,
) -> Option<Vec<Token>> {
    for class in classes.clone() {
        match tokenize_custom_definitions(definitions, class, source) {
            Ok(None) => {}
            result => return result.ok().flatten(),
        }
    }
    let class = classes
        .into_iter()
        .find(|class| highlighter_language(class).is_some())?;
    let tokens = tokenize(class, source).ok()?;
    // The language is known even if its tokens are not.
    Some(tokens.unwrap_or_else(|| {
        vec![Token {
            kind: TokenKind::Normal,
            text: source.to_owned(),
        }]
    }))
}

/// What keeps code from being highlighted although its language is known.
fn highlighting_error(
    definitions: &[CustomSyntaxDefinition],
    classes: &[String],
    source: &str,
) -> Option<CustomSyntaxError> {
    for class in classes {
        match tokenize_custom_definitions(definitions, class, source) {
            Ok(None) => {}
            result => return result.err(),
        }
    }
    let class = classes
        .iter()
        .find(|class| highlighter_language(class).is_some())?;
    // Shorter code cannot reach any limit of a lexer, so it is not split twice.
    let has_lexer = highlighter_language(class).is_some_and(lexers::is_known);
    if has_lexer && source.len() <= MAX_CODE_TOKENS {
        return None;
    }
    tokenize(class, source).err()
}

/// Whether the lines of a code block get numbers, which also makes it source
/// code if no class names its language.
pub(crate) fn numbers_lines(
    definitions: &[CustomSyntaxDefinition],
    classes: &[String],
    source: &str,
) -> bool {
    let is_asked = classes
        .iter()
        .any(|class| matches!(class.as_str(), "numberLines" | "number-lines"));
    is_asked && definition_fault(definitions, classes, source).is_none()
}

/// The mistake that keeps the definition for these classes from being used.
pub(crate) fn definition_fault(
    definitions: &[CustomSyntaxDefinition],
    classes: &[String],
    source: &str,
) -> Option<String> {
    match highlighting_error(definitions, classes, source)? {
        CustomSyntaxError::Definition(fault) => Some(fault),
        CustomSyntaxError::Limit(_) => None,
    }
}

/// Report code that stays plain in `writer` because of a mistake in a syntax
/// definition, a limit or a style that the writer does not have.
pub fn warn_about_definitions(
    document: &Document,
    options: &FormatOptions,
    writer: &str,
    context: &mut ConversionContext,
) {
    let definitions = &options.syntax_definition;
    let is_highlighted = !matches!(
        options.syntax_highlighting,
        SyntaxHighlighting::None | SyntaxHighlighting::Idiomatic
    );
    // Pandoc highlights code for ansi and pptx too, but says nothing there.
    let reports = matches!(
        writer,
        "beamer"
            | "chunkedhtml"
            | "context"
            | "docx"
            | "dzslides"
            | "epub"
            | "epub2"
            | "epub3"
            | "fodt"
            | "html"
            | "html4"
            | "html5"
            | "latex"
            | "man"
            | "ms"
            | "odt"
            | "opendocument"
            | "pdf"
            | "revealjs"
            | "s5"
            | "slideous"
            | "slidy"
    );
    // Only Folioforge has limits, so every writer that highlights tells of them.
    // Typst highlights code by itself unless a style is asked for.
    let highlights = reports
        || matches!(writer, "ansi" | "pptx")
        || (writer == "typst" && options.syntax_highlighting != SyntaxHighlighting::Default);
    let is_refused =
        writer == "ansi" && options.syntax_highlighting == SyntaxHighlighting::Idiomatic;
    if !is_refused && (!is_highlighted || !highlights) {
        return;
    }
    let code = RefCell::new(Vec::new());
    crate::xml_doc::walk_blocks(
        &document.blocks,
        &mut |block| {
            if let Block::CodeBlock(attr, source) = block {
                code.borrow_mut().push((attr, source));
            }
        },
        &mut |inline| {
            if let Inline::Code(attr, source) = inline
                && writer != "man"
            {
                code.borrow_mut().push((attr, source));
            }
        },
    );
    for (attr, source) in code.into_inner() {
        if is_refused {
            if !attr.classes.is_empty() {
                context.warn(
                    DiagnosticCode::HighlightingFallback,
                    "Could not highlight code block:\n  no idiomatic highlighting in ANSI",
                    None,
                );
            }
            continue;
        }
        let fault = match highlighting_error(definitions, &attr.classes, source) {
            Some(CustomSyntaxError::Definition(fault)) if reports => Some(fault),
            Some(CustomSyntaxError::Limit(limit)) => Some(limit),
            _ => None,
        };
        if let Some(fault) = fault {
            context.warn(
                DiagnosticCode::HighlightingFallback,
                format!("Could not highlight code block: {fault}"),
                None,
            );
        }
    }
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
            Self::RegionMarker => Some("re"),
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
            Self::RegionMarker => "RegionMarkerTok",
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

/// The language that highlights code of a class: its name, its short name as
/// `--list-highlight-languages` gives it, or a file name such as `tide.py`.
const CASE_SENSITIVE_SHORT_LANGUAGE_CLASSES: &[&str] = &[
    "C", "CS", "Cs", "D", "DI", "DO", "F", "GO", "Go", "H", "HX", "Hx", "J", "K", "LY", "M", "M4",
    "PL", "Q", "R", "S", "V",
];

pub(crate) fn highlighter_language(class: &str) -> Option<&'static str> {
    let short_alphanumeric = class.len() <= 2 && class.chars().all(|ch| ch.is_ascii_alphanumeric());
    if short_alphanumeric
        && class != class.to_ascii_lowercase()
        && CASE_SENSITIVE_SHORT_LANGUAGE_CLASSES
            .binary_search(&class)
            .is_err()
    {
        return None;
    }
    reference_language(class)
        .or_else(|| short_name_language(class))
        .or_else(|| file_name_language(class))
}

/// The language of a short name that is not also a long name or an extension.
#[rustfmt::skip]
pub(crate) fn short_name_language(class: &str) -> Option<&'static str> {
    Some(match class.to_ascii_lowercase().as_str() {
        "actionscript" | "actionscript 2.0" => "actionscript 2.0",
        "apache" => "apache",
        "common lisp" | "commonlisp" => "common lisp",
        "debiancontrol" => "debiancontrol",
        "django html template" | "djangotemplate" => "django html template",
        "dosbat" | "ms-dos batch" => "ms-dos batch",
        "elixireex" => "elixir/eex",
        "elixirheex" => "elixir/heex",
        "fortran (fixed format)" | "fortranfixed" => "fortran (fixed format)",
        "fortran (free format)" | "fortranfree" => "fortran (free format)",
        "gcc" => "gcc",
        "gdscript" => "gdscript",
        "gnu assembler" | "gnuassembler" => "gnu assembler",
        "gnu m4" => "gnu m4",
        "ini files" => "ini files",
        "intel x86 (fasm)" => "intel x86 (fasm)",
        "iso c++" | "isocpp" => "iso c++",
        "javascript react (jsx)" | "javascriptreact" => "javascript react (jsx)",
        "literate haskell" | "literatehaskell" => "literate haskell",
        "literatecurry" => "literatecurry",
        "log file (simplified)" | "logfile" => "log file (simplified)",
        "mandoc" | "troff mandoc" => "troff mandoc",
        "metafont" => "metapost/metafont",
        "mips" => "mips",
        "modula2" => "modula-2",
        "modula3" => "modula-3",
        "mustache/handlebars (html)" => "mustache/handlebars (html)",
        "nasm" => "nasm",
        "nginx configuration" => "nginx configuration",
        "objective caml" | "ocaml" => "objective caml",
        "objective caml ocamllex" | "ocamllex" => "objective caml ocamllex",
        "objective caml ocamlyacc" | "ocamlyacc" => "objective caml ocamlyacc",
        "objectivec" => "objective-c",
        "objectivecpp" => "objective-c++",
        "org mode" | "orgmode" => "org mode",
        "povray" => "pov-ray",
        "r markdown" | "rmarkdown" => "r markdown",
        "r script" => "r script",
        "rdoc" => "rdoc",
        "relax ng" | "relaxng" => "relax ng",
        "relaxngcompact" => "relaxng-compact",
        "rest" => "restructuredtext",
        "rich text format" => "rich text format",
        "spdxcomments" => "spdxcomments",
        "sqlmysql" => "sqlmysql",
        "sqlpostgresql" => "sqlpostgresql",
        "tlaplus" => "tla+",
        "todo" => "todo",
        "xorg" => "xorg",
        "yacc" => "yacc/bison",
        _ => return None,
    })
}

/// The language of a file name's extension, whose case counts. Names of
/// languages that no file has as its extension do not count.
#[rustfmt::skip]
pub(crate) fn file_name_language(class: &str) -> Option<&'static str> {
    let extension = class
        .rsplit_once('.')
        .map_or(class, |(_, extension)| extension);
    match extension {
        "C" => return Some("c"),
        "H" => return Some("c++"),
        "R" | "q" => return Some("r script"),
        "S" => return Some("gnu assembler"),
        "html" => return Some("django html template"),
        "ats" | "bibtex" | "c#" | "changelog" | "clojure" | "cobol" | "coffeescript" | "coldfusion"
        | "comments" | "context" | "crystal" | "default" | "dockerfile" | "doxygenlua" | "eiffel"
        | "elixir" | "elixir/eex" | "elixir/heex" | "erlang" | "fsharp" | "gap" | "gprbuild"
        | "haskell" | "haxe" | "idris" | "j" | "javadoc" | "javascript" | "julia" | "kotlin"
        | "latex" | "lex/flex" | "lilypond" | "llvm" | "makefile" | "mathematica" | "matlab"
        | "maxima" | "meson" | "metapost/metafont" | "modelines" | "modula-2" | "modula-3"
        | "monobasic" | "noweb" | "objective-c" | "objective-c++" | "opencl" | "pascal" | "perl"
        | "php" | "postscript" | "pov-ray" | "powershell" | "protobuf" | "purebasic" | "purescript"
        | "python" | "quarto" | "racket" | "relaxng-compact" | "restructuredtext" | "roff" | "ruby"
        | "ruby/rails/rhtml" | "rust" | "scilab" | "stata" | "systemverilog" | "tcl/tk"
        | "terraform" | "texinfo" | "tla+" | "typescript" | "typst" | "verilog" | "yacc/bison" => {
            return None;
        }
        _ => {}
    }
    if extension.chars().any(char::is_uppercase) {
        return None;
    }
    reference_language(extension)
}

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
        "ad" if class == "ad" => "asciidoc",
        "adoc" if class == "adoc" => "asciidoc",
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

pub(crate) fn validate_style(
    highlighting: &SyntaxHighlighting,
    format: &str,
) -> Result<(), FormatError> {
    match highlighting {
        SyntaxHighlighting::Style(style) if !is_supported_style(style) => Err(FormatError::new(
            format,
            format!("unsupported syntax-highlighting style {style:?}"),
        )),
        _ => Ok(()),
    }
}

/// The number of the first line, which is 1 unless `startFrom` is a whole
/// number as Haskell writes them: also negative, hexadecimal or in parentheses.
pub fn start_line(attr: &Attr) -> i64 {
    attr.key_values
        .iter()
        .find(|(key, _)| key == "startFrom")
        .and_then(|(_, value)| whole_number(value))
        .unwrap_or(1)
}

fn whole_number(text: &str) -> Option<i64> {
    let mut text = text.trim();
    while let Some(inner) = text.strip_prefix('(') {
        text = inner.strip_suffix(')')?.trim();
    }
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits.trim_start()),
        None => (1, text),
    };
    let (radix, digits) = match digits.get(..2) {
        Some("0x" | "0X") => (16, &digits[2..]),
        Some("0o" | "0O") => (8, &digits[2..]),
        _ => (10, digits),
    };
    if !digits.starts_with(|digit: char| digit.is_ascii_hexdigit()) {
        return None;
    }
    let number = i64::from_str_radix(digits, radix).ok()?;
    // Leaves room for the numbers of the lines that follow.
    (number <= i64::from(u32::MAX)).then_some(sign * number)
}

const MAX_CODE_BYTES: usize = 8 * 1024 * 1024;
/// For grammars that take more than linear time on long lines, which the
/// lexers here do not.
const MAX_LINE_BYTES: usize = 64 * 1024;
const MAX_CODE_TOKENS: usize = 2_000_000;

/// The least number of steps that a definition may take before a lexer takes over.
/// Ordinary code of 80 bytes takes at most 8,000, and some short code of Bash would
/// take any number.
const MIN_STEPS_BEFORE_LEXER: usize = 200_000;

fn syntax_set() -> &'static SyntaxSet {
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    SYNTAXES.get_or_init(two_face::syntax::extra_no_newlines)
}

/// Tokenize a supported language while preserving every source byte.
///
/// Unknown languages return `Ok(None)` so a writer can render the source
/// unchanged. Very large source blocks fail explicitly rather than spending an
/// unbounded amount of time in a syntax grammar.
pub fn tokenize(language: &str, source: &str) -> Result<Option<Vec<Token>>, CustomSyntaxError> {
    if source.len() > MAX_CODE_BYTES {
        return Err(CustomSyntaxError::Limit(format!(
            "code block exceeds the {MAX_CODE_BYTES} byte syntax-highlighting limit"
        )));
    }
    if let Some(name) = highlighter_language(language) {
        // Pandoc reads the same definitions. A lexer stands for one that is not bundled,
        // and takes over for code that reaches a limit of the definition.
        let most_steps = if lexers::is_known(name) {
            MIN_STEPS_BEFORE_LEXER
        } else {
            tokenizer::MAX_STEPS
        };
        let by_definition = tokenizer::tokenize_bundled(name, source, most_steps);
        if let Some(Ok(tokens)) = by_definition {
            return Ok(Some(tokens));
        }
        if let Some(tokens) = lexers::tokenize(name, source) {
            if tokens.len() > MAX_CODE_TOKENS {
                return Err(CustomSyntaxError::Limit(
                    "code block exceeds the syntax-highlighting token limit".into(),
                ));
            }
            return Ok(Some(tokens));
        }
        if let Some(fault) = by_definition {
            return fault.map(Some);
        }
    }
    tokenize_generic(language, source).map_err(CustomSyntaxError::Limit)
}

/// Tokenize by a generic grammar, for languages without a lexer or a syntax
/// definition here.
fn tokenize_generic(language: &str, source: &str) -> Result<Option<Vec<Token>>, String> {
    let syntaxes = syntax_set();
    let Some(syntax) = syntaxes.find_syntax_by_token(language) else {
        return Ok(None);
    };
    if source
        .split_inclusive('\n')
        .any(|line| line.len() > MAX_LINE_BYTES)
    {
        return Err(format!(
            "code line exceeds the {} byte syntax-highlighting limit",
            MAX_LINE_BYTES
        ));
    }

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

/// The length in `text` of the prefix that `prefix` matches.
fn prefix_length(text: &str, prefix: &str, ignore_case: bool) -> Option<usize> {
    if !ignore_case {
        return text.starts_with(prefix).then_some(prefix.len());
    }
    let mut length = 0;
    let mut characters = text.chars();
    for wanted in prefix.chars() {
        let found = characters.next()?;
        if !found.to_lowercase().eq(wanted.to_lowercase()) {
            return None;
        }
        length += found.len_utf8();
    }
    Some(length)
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
        MAX_CODE_BYTES, MAX_CODE_TOKENS, MAX_LINE_BYTES, TokenKind, highlighter_language,
        highlighting_error, start_line, tokenize, tokenize_classes,
    };
    use folio_core::model::Attr;

    // The definitions of R, C and Lua are not bundled, so their lexers stand in.
    #[test]
    fn code_in_a_language_that_is_not_bundled_gets_the_tokens_of_its_lexer() {
        for (language, source, kind, text) in [
            ("rmarkdown", "a `r f(TRUE)` b", TokenKind::Constant, "TRUE"),
            // The end of the code is not part of the string before it.
            ("rmarkdown", "a `r \"b\"` c", TokenKind::String, "\"b\""),
            ("rmarkdown", "a `r 'b'` c", TokenKind::String, "'b'"),
            // A brace in a string does not end the example.
            (
                "rdoc",
                "\\examples{f(\"\\n}\", n = 2)}",
                TokenKind::Attribute,
                "n =",
            ),
            (
                "rmarkdown",
                "```{r}\nx <- \"a\nb\"\n```\n`r 1`",
                TokenKind::String,
                "b\"",
            ),
            (
                "rdoc",
                "\\examples{\nf(x, n = 2)\n}",
                TokenKind::Attribute,
                "n =",
            ),
            (
                "markdown",
                "```c\n/* é\n```\n*/ int x;\n```\n",
                TokenKind::Comment,
                "*/",
            ),
            // A mark in the comment does not end it.
            (
                "markdown",
                "```c\n/* TODO\n```\n*/ int x;\n```\n",
                TokenKind::Comment,
                "*/",
            ),
            // The string goes on after the line end, but not after its quote.
            (
                "markdown",
                "```php\necho \"a\n$b\";\n```\nc\n",
                TokenKind::Information,
                "```",
            ),
            (
                "context",
                "\\startluacode\nlocal x\n\\stopluacode",
                TokenKind::Keyword,
                "local",
            ),
        ] {
            let tokens = tokenize(language, source).unwrap().unwrap();
            let all = tokens.iter().map(|token| token.text.as_str());
            assert_eq!(all.collect::<String>(), source);
            let is_found = tokens
                .iter()
                .any(|token| token.kind == kind && token.text.ends_with(text));
            assert!(is_found, "{language}: {tokens:?}");
        }
    }

    #[test]
    fn many_pieces_of_another_language_take_linear_time() {
        for (language, open, unit) in [
            ("rmarkdown", "", "`r x` "),
            ("rmarkdown", "```{r}\n", "x <- 1\n"),
            ("rmarkdown", "```{r}\n", "f(\"a"),
            ("rdoc", "\\examples{", "x {"),
            ("markdown", "```php\n", "f(\"a"),
            ("markdown", "```c\n", "f(\"a\\\n"),
            ("markdown", "```lua\n", "f([[a"),
            ("context", "\\startluacode\n", "f(\"a\n"),
        ] {
            let limit = std::time::Duration::from_secs(2);
            crate::linear_time::assert_linear(
                &format!("{language}: {unit:?}"),
                5_000,
                limit,
                |size| {
                    let source = format!("{open}{}", unit.repeat(size));
                    let tokens = tokenize(language, &source).unwrap().unwrap();
                    let length = tokens.iter().map(|token| token.text.len()).sum::<usize>();
                    assert_eq!(length, source.len());
                },
            );
        }
    }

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
    fn asciidoc_short_aliases_are_lowercase_only() {
        assert_eq!(highlighter_language("ad"), Some("asciidoc"));
        assert_eq!(highlighter_language("adoc"), Some("asciidoc"));
        assert_eq!(highlighter_language("AD"), None);
        assert_eq!(highlighter_language("ADOC"), None);
    }

    #[test]
    fn unknown_languages_are_reported_without_changing_source() {
        assert!(tokenize("not-a-language", "unchanged\n").unwrap().is_none());
    }

    #[test]
    fn short_language_aliases_keep_pandocs_case_rules() {
        assert!(highlighter_language("ad").is_some());
        assert!(highlighter_language("AD").is_none());
        assert!(highlighter_language("Ad").is_none());
        assert!(highlighter_language("js").is_some());
        assert!(highlighter_language("JS").is_none());
        assert!(highlighter_language("Cs").is_some());
        assert!(highlighter_language("Go").is_some());
    }

    #[test]
    fn code_lines_start_at_any_whole_number_and_else_at_one() {
        assert_eq!(start_line(&Attr::empty()), 1);
        for (value, expected) in [
            ("7", 7),
            ("0", 0),
            ("-3", -3),
            (" 4\n", 4),
            ("(4)", 4),
            ("0x10", 16),
            ("3000000", 3_000_000),
            ("", 1),
            ("zero", 1),
            ("4x", 1),
            ("+5", 1),
            ("4.5", 1),
            ("99999999999999999999", 1),
        ] {
            let attr = Attr {
                key_values: vec![("startFrom".into(), value.into())],
                ..Attr::empty()
            };
            assert_eq!(start_line(&attr), expected, "{value:?}");
        }
    }

    #[test]
    fn long_lines_and_many_tokens_are_highlighted() {
        let line = format!("[{}]", "\"a\",".repeat(20_000));
        assert!(tokenize("json", &line).unwrap().unwrap().len() > 10_000);
        assert!(tokenize("rust", &"//x\n".repeat(150_000)).is_ok());
    }

    #[test]
    fn highlighting_limits_are_enforced() {
        for (language, source, limit) in [
            ("scss", "x".repeat(MAX_LINE_BYTES + 1), "code line"),
            (
                "json",
                " ".repeat(MAX_CODE_BYTES + 1),
                "code block exceeds the 8388608",
            ),
            ("json", "1,".repeat(MAX_CODE_TOKENS / 2 + 1), "token limit"),
        ] {
            let message = tokenize(language, &source).unwrap_err();
            assert!(message.to_string().contains(limit), "{message}");
            let classes = [language.to_owned()];
            assert_eq!(highlighting_error(&[], &classes, &source), Some(message));
            assert_eq!(tokenize_classes(&[], &classes, &source), None);
        }
    }
}
