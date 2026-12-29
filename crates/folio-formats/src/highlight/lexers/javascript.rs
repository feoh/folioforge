//! JavaScript and TypeScript.
use super::{Lexer, TokenKind, Words, is_word_character, word_kind};

/// Objects of the language, of browsers and of Node.
const BUILT_IN: &[&str] = &[
    "Array",
    "ArrayBuffer",
    "ArrayBufferView",
    "Atomics",
    "Attr",
    "AudioContext",
    "BigInt",
    "BigInt64Array",
    "BigUint64Array",
    "Blob",
    "Boolean",
    "Buffer",
    "CSSStyleDeclaration",
    "CSSStyleSheet",
    "CanvasRenderingContext2D",
    "CharacterData",
    "CloseEvent",
    "Comment",
    "Console",
    "Crypto",
    "CryptoKey",
    "CustomEvent",
    "DOMException",
    "DOMTokenList",
    "DataView",
    "Date",
    "Document",
    "DocumentFragment",
    "DocumentType",
    "DragEvent",
    "Element",
    "Error",
    "ErrorEvent",
    "EvalError",
    "Event",
    "EventEmitter",
    "EventListener",
    "EventSource",
    "EventTarget",
    "File",
    "FileList",
    "FileReader",
    "FinalizationRegistry",
    "Float32Array",
    "Float64Array",
    "FormData",
    "Function",
    "Generator",
    "GeneratorFunction",
    "HTMLAnchorElement",
    "HTMLAudioElement",
    "HTMLBodyElement",
    "HTMLButtonElement",
    "HTMLCanvasElement",
    "HTMLCollection",
    "HTMLDivElement",
    "HTMLDocument",
    "HTMLElement",
    "HTMLFormElement",
    "HTMLHeadElement",
    "HTMLHeadingElement",
    "HTMLHtmlElement",
    "HTMLIFrameElement",
    "HTMLImageElement",
    "HTMLInputElement",
    "HTMLLIElement",
    "HTMLLabelElement",
    "HTMLLinkElement",
    "HTMLMediaElement",
    "HTMLMetaElement",
    "HTMLOptionElement",
    "HTMLParagraphElement",
    "HTMLScriptElement",
    "HTMLSelectElement",
    "HTMLSpanElement",
    "HTMLTableElement",
    "HTMLTextAreaElement",
    "HTMLUListElement",
    "HTMLVideoElement",
    "HashChangeEvent",
    "History",
    "ImageData",
    "InputEvent",
    "Int16Array",
    "Int32Array",
    "Int8Array",
    "InternalError",
    "Intl",
    "JSON",
    "KeyboardEvent",
    "Location",
    "Map",
    "Math",
    "MessageChannel",
    "MessageEvent",
    "MessagePort",
    "MouseEvent",
    "MutationObserver",
    "NamedNodeMap",
    "Navigator",
    "Node",
    "NodeFilter",
    "NodeIterator",
    "NodeList",
    "Notification",
    "Number",
    "Object",
    "Performance",
    "PerformanceEntry",
    "PerformanceMark",
    "PerformanceMeasure",
    "PerformanceObserver",
    "PerformanceObserverEntryList",
    "PerformanceResourceTiming",
    "PointerEvent",
    "PopStateEvent",
    "ProcessingInstruction",
    "ProgressEvent",
    "Promise",
    "Proxy",
    "Range",
    "RangeError",
    "ReferenceError",
    "Reflect",
    "RegExp",
    "SVGElement",
    "SVGSVGElement",
    "ServiceWorker",
    "Set",
    "SharedArrayBuffer",
    "SharedWorker",
    "Storage",
    "StorageEvent",
    "String",
    "StyleSheet",
    "SubtleCrypto",
    "Symbol",
    "SyntaxError",
    "Text",
    "TimeRanges",
    "Touch",
    "TouchEvent",
    "TouchList",
    "TreeWalker",
    "TypeError",
    "UIEvent",
    "URIError",
    "Uint16Array",
    "Uint32Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "ValidityState",
    "WeakMap",
    "WeakRef",
    "WeakSet",
    "WebGLRenderingContext",
    "WebSocket",
    "WheelEvent",
    "Window",
    "Worker",
    "XMLHttpRequest",
    "XMLSerializer",
    "XPathResult",
    "XSLTProcessor",
    "__dirname",
    "__filename",
    "console",
    "document",
    "event",
    "global",
    "navigator",
    "performance",
    "process",
    "screen",
    "window",
];

const JAVASCRIPT_WORDS: Words = &[
    (TokenKind::BuiltIn, BUILT_IN),
    (
        TokenKind::ControlFlow,
        &[
            "await", "break", "case", "catch", "continue", "debugger", "do", "else", "finally",
            "for", "if", "return", "switch", "throw", "try", "while", "with",
        ],
    ),
    (
        TokenKind::Import,
        &["as", "default", "export", "from", "import", "package"],
    ),
    (
        TokenKind::Keyword,
        &[
            "Infinity",
            "NaN",
            "arguments",
            "async",
            "class",
            "const",
            "delete",
            "enum",
            "extends",
            "false",
            "function",
            "get",
            "implements",
            "in",
            "instanceof",
            "interface",
            "let",
            "new",
            "null",
            "of",
            "private",
            "protected",
            "public",
            "set",
            "static",
            "super",
            "this",
            "true",
            "typeof",
            "undefined",
            "var",
            "void",
            "yield",
        ],
    ),
];

const TYPESCRIPT_WORDS: Words = &[
    (TokenKind::BuiltIn, BUILT_IN),
    (
        TokenKind::ControlFlow,
        &[
            "await", "break", "case", "catch", "continue", "debugger", "do", "else", "finally",
            "for", "if", "return", "switch", "throw", "try", "while", "with",
        ],
    ),
    (
        TokenKind::Import,
        &[
            "as",
            "default",
            "export",
            "from",
            "import",
            "module",
            "namespace",
            "package",
        ],
    ),
    (
        TokenKind::Keyword,
        &[
            "Infinity",
            "NaN",
            "abstract",
            "arguments",
            "async",
            "class",
            "const",
            "constructor",
            "declare",
            "delete",
            "enum",
            "extends",
            "false",
            "function",
            "get",
            "implements",
            "in",
            "infer",
            "instanceof",
            "interface",
            "keyof",
            "let",
            "new",
            "null",
            "object",
            "of",
            "private",
            "protected",
            "public",
            "readonly",
            "set",
            "static",
            "super",
            "this",
            "true",
            "type",
            "typeof",
            "undefined",
            "var",
            "void",
            "yield",
        ],
    ),
];
/// Names of types, which count as such only where a type is expected.
const TYPES: &[&str] = &[
    "any",
    "bigint",
    "boolean",
    "never",
    "null",
    "number",
    "object",
    "string",
    "symbol",
    "undefined",
    "unknown",
    "void",
];

/// Constants of `Math` and `Number`.
const CONSTANTS: &[&str] = &[
    "E",
    "EPSILON",
    "LN10",
    "LN2",
    "LOG10E",
    "LOG2E",
    "MAX_SAFE_INTEGER",
    "MAX_VALUE",
    "MIN_SAFE_INTEGER",
    "MIN_VALUE",
    "NEGATIVE_INFINITY",
    "PI",
    "POSITIVE_INFINITY",
    "SQRT1_2",
    "SQRT2",
];

/// Types made from other types, which stand out where a type is expected.
const UTILITY_TYPES: &[&str] = &[
    "Exclude",
    "Extract",
    "InstanceType",
    "NonNullable",
    "Omit",
    "Partial",
    "Pick",
    "Readonly",
    "Record",
    "Required",
    "ReturnType",
    "ThisType",
];

#[derive(Clone, Copy, PartialEq)]
enum Brace {
    Block,
    /// `${` inside a template string.
    Substitution,
}

struct State {
    is_typescript: bool,
    braces: Vec<Brace>,
    /// The last character or word that is not white space or a comment.
    previous: Previous,
    /// Conditional operators that still wait for their colon.
    conditionals: usize,
    in_type: bool,
    /// Open type parameter lists, as far as a scan can tell.
    angles: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Previous {
    /// An operand, after which a slash divides.
    Operand,
    /// A keyword such as `return`, after which an expression starts.
    Word,
    /// TypeScript's `import` or `export`, which `type` may qualify.
    Import,
    Namespace,
    Symbol(char),
}

pub(super) fn run(lexer: &mut Lexer<'_>, is_typescript: bool) {
    let mut state = State {
        is_typescript,
        braces: Vec::new(),
        previous: Previous::Symbol(';'),
        conditionals: 0,
        in_type: false,
        angles: 0,
    };
    while let Some(character) = lexer.peek() {
        if character.is_whitespace() {
            lexer.take_span(TokenKind::Normal, char::is_whitespace);
        } else if lexer.starts_with("//") {
            match super::doxygen::line_length(lexer.rest()) {
                0 => lexer.comment(lexer.line_length()),
                length => super::doxygen::documentation(lexer, length),
            }
        } else if lexer.starts_with("/*") {
            match super::doxygen::block_length(lexer.rest()) {
                0 => lexer.comment(lexer.length_through(2, "*/")),
                length => super::doxygen::documentation(lexer, length),
            }
        } else if matches!(character, '"' | '\'') {
            string(lexer, character);
            state.previous = Previous::Operand;
        } else if character == '`' {
            lexer.take(TokenKind::VerbatimString, 1);
            template(lexer, &mut state);
        } else if character == '/'
            && state.previous != Previous::Operand
            && regular_expression(lexer)
        {
            state.previous = Previous::Operand;
        } else if character.is_ascii_digit() {
            number(lexer);
            state.previous = Previous::Operand;
        } else if character.is_alphabetic() || matches!(character, '_' | '$') {
            word(lexer, &mut state);
        } else {
            symbol(lexer, &mut state, character);
        }
    }
}

fn symbol(lexer: &mut Lexer<'_>, state: &mut State, character: char) {
    match character {
        '{' => {
            state.braces.push(Brace::Block);
            state.in_type = false;
            lexer.take(TokenKind::Normal, 1);
        }
        '}' => {
            if state.braces.pop() == Some(Brace::Substitution) {
                lexer.take(TokenKind::SpecialChar, 1);
                return template(lexer, state);
            }
            lexer.take(TokenKind::Normal, 1);
        }
        ')' | ']' => {
            lexer.take(TokenKind::Normal, 1);
            state.previous = Previous::Operand;
            return;
        }
        '(' | '[' | '#' | '@' | '\\' => lexer.take(TokenKind::Normal, 1),
        _ if "+-*/%=<>!&|^~?:;,.".contains(character) => {
            if lexer.starts_with("=>") {
                lexer.take(TokenKind::Keyword, 2);
                state.previous = Previous::Symbol('=');
                return;
            }
            match character {
                '?' if lexer.starts_with("?:") => {
                    lexer.take(TokenKind::Operator, 2);
                    state.in_type = true;
                    state.previous = Previous::Symbol(':');
                    return;
                }
                '?' if !lexer.starts_with("?.") && !lexer.starts_with("??") => {
                    state.conditionals += 1;
                }
                ':' if state.conditionals > 0 => state.conditionals -= 1,
                ':' => state.in_type = true,
                '<' => {
                    state.in_type = true;
                    state.angles += 1;
                }
                ';' => {
                    state.angles = 0;
                    state.in_type = false;
                    state.conditionals = 0;
                }
                '=' => state.in_type = state.previous == Previous::Word || state.angles > 0,
                '>' => state.angles = state.angles.saturating_sub(1),
                _ => {}
            }
            let length = if lexer.starts_with("??") || lexer.starts_with("?.") {
                2
            } else {
                1
            };
            lexer.take(TokenKind::Operator, length);
        }
        _ => lexer.take_char(TokenKind::Normal),
    }
    let last = lexer.previous().unwrap_or(character);
    state.previous = Previous::Symbol(last);
}

fn word(lexer: &mut Lexer<'_>, state: &mut State) {
    let length = lexer.span(|character| is_word_character(character) || character == '$');
    let word = &lexer.rest()[..length];
    let next = lexer.next_visible(length);
    let before = state.previous;
    state.previous = Previous::Operand;
    let spreads = lexer.source[..lexer.position].ends_with("...");
    if matches!(before, Previous::Symbol('.' | '#')) && word != "import" && !spreads {
        let is_property =
            before == Previous::Symbol('.') || lexer.source[..lexer.position].ends_with(".#");
        let kind = match (is_property, next) {
            (_, Some('(')) => TokenKind::Function,
            (true, _) if CONSTANTS.contains(&word) && follows_constant_owner(lexer) => {
                TokenKind::Constant
            }
            (_, Some('<')) if state.is_typescript && calls_with_types(&lexer.rest()[length..]) => {
                TokenKind::Function
            }
            (true, _) => TokenKind::Attribute,
            (false, _) => TokenKind::Normal,
        };
        return lexer.take(kind, length);
    }
    let is_key =
        !state.is_typescript && next == Some(':') && matches!(before, Previous::Symbol('{' | ','));
    let names_member = state.is_typescript
        && matches!(before, Previous::Symbol('(' | ',' | '{' | ';'))
        && lexer.rest()[length..].starts_with([':', '?']);
    let is_constructor = word == "constructor" && !state.is_typescript;
    let words = if state.is_typescript {
        TYPESCRIPT_WORDS
    } else {
        JAVASCRIPT_WORDS
    };
    let imports_types = matches!(before, Previous::Import) && word == "type";
    let kind = if imports_types || (before == Previous::Namespace && next == Some('{')) {
        if imports_types {
            TokenKind::Import
        } else {
            TokenKind::Type
        }
    } else if word == "default" && next == Some(':') && !state.braces.is_empty() {
        TokenKind::ControlFlow
    } else if is_key || (state.is_typescript && state.in_type && TYPES.contains(&word)) {
        TokenKind::Type
    } else if state.is_typescript && matches!(word, "this" | "asserts") && next == Some(':') {
        TokenKind::Normal
    } else if state.is_typescript && state.in_type && UTILITY_TYPES.contains(&word) {
        TokenKind::BuiltIn
    } else if names_member && BUILT_IN.binary_search(&word).is_ok() {
        TokenKind::Normal
    } else if let Some(kind) = word_kind(words, word).filter(|_| !is_constructor) {
        kind
    } else if state.is_typescript
        && matches!(word, "is" | "asserts" | "never" | "unique")
        && next.is_some_and(is_word_character)
    {
        TokenKind::Keyword
    } else if CONSTANTS.contains(&word) {
        TokenKind::Constant
    } else if word == "require" && next == Some('(') {
        TokenKind::Preprocessor
    } else if next == Some('(')
        || (state.is_typescript && next == Some('<') && calls_with_types(&lexer.rest()[length..]))
    {
        TokenKind::Function
    } else if !state.is_typescript && is_constant_name(word) && next == Some('=') {
        TokenKind::Constant
    } else {
        TokenKind::Normal
    };
    lexer.take(kind, length);
    if matches!(
        kind,
        TokenKind::Keyword | TokenKind::ControlFlow | TokenKind::Import
    ) && !matches!(
        word,
        "this"
            | "super"
            | "null"
            | "true"
            | "false"
            | "undefined"
            | "NaN"
            | "Infinity"
            | "arguments"
    ) {
        state.previous = Previous::Word;
    }
    if state.is_typescript && matches!(word, "as" | "is" | "keyof" | "extends") {
        state.in_type = true;
    }
    if word == "export" && state.is_typescript && lexer.rest().starts_with(" type ") {
        lexer.take(TokenKind::Import, " type".len());
        state.previous = Previous::Word;
        return;
    }
    if state.is_typescript {
        match word {
            "import" | "export" => state.previous = Previous::Import,
            "namespace" => state.previous = Previous::Namespace,
            _ => {}
        }
    }
    if word == "type" && state.is_typescript && !imports_types {
        // The equals sign of a type alias introduces a type.
        lexer.take_span(TokenKind::Normal, char::is_whitespace);
        let name = lexer.word();
        if !name.is_empty() && word_kind(words, name).is_none() {
            lexer.take(TokenKind::Normal, name.len());
        }
    }
}

/// Whether the name before the last dot is an object with constants.
fn follows_constant_owner(lexer: &Lexer<'_>) -> bool {
    let before = &lexer.source[..lexer.position];
    before.ends_with("Math.") || before.ends_with("Number.")
}

/// Whether type arguments and then an opening parenthesis follow a name.
fn calls_with_types(rest: &str) -> bool {
    let mut depth = 0usize;
    for (index, character) in rest.char_indices().take(200) {
        match character {
            '<' => depth += 1,
            '>' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return rest[index + 1..].starts_with('(');
                }
            }
            ';' | '(' | ')' => return false,
            _ => {}
        }
    }
    false
}

fn is_constant_name(word: &str) -> bool {
    word.len() > 1
        && word.starts_with(|character: char| character.is_ascii_uppercase())
        && word.chars().all(|character| {
            character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
        })
}

fn escape_length(text: &str) -> usize {
    let digits = |start: usize, limit: usize| {
        text.bytes()
            .skip(start)
            .take(limit)
            .take_while(u8::is_ascii_hexdigit)
            .count()
    };
    match text[1..].chars().next() {
        Some('x') => 2 + digits(2, 2),
        Some('u') if text[2..].starts_with('{') => {
            let count = digits(3, 6);
            if text[3 + count..].starts_with('}') {
                4 + count
            } else {
                2
            }
        }
        Some('u') => 2 + digits(2, 4),
        Some('\n') | None => 1,
        Some(other) => 1 + other.len_utf8(),
    }
}

fn string(lexer: &mut Lexer<'_>, quote: char) {
    lexer.take(TokenKind::String, 1);
    while let Some(character) = lexer.peek() {
        match character {
            '\\' => {
                let length = escape_length(lexer.rest());
                lexer.take(TokenKind::SpecialChar, length);
                if length == 1 && lexer.peek() == Some('\n') {
                    lexer.take(TokenKind::Normal, 1);
                }
            }
            '\n' => return,
            _ if character == quote => return lexer.take(TokenKind::String, 1),
            _ => lexer.take_span(TokenKind::String, |character| {
                character != quote && !matches!(character, '\n' | '\\')
            }),
        }
    }
}

/// The text of a template string up to its end or its next substitution.
fn template(lexer: &mut Lexer<'_>, state: &mut State) {
    while let Some(character) = lexer.peek() {
        match character {
            '`' => {
                lexer.take(TokenKind::VerbatimString, 1);
                break;
            }
            '\\' => lexer.take(TokenKind::SpecialChar, escape_length(lexer.rest())),
            '$' if lexer.starts_with("${") => {
                lexer.take(TokenKind::SpecialChar, 2);
                state.braces.push(Brace::Substitution);
                state.previous = Previous::Symbol('(');
                return;
            }
            '\n' => lexer.take(TokenKind::Normal, 1),
            _ => lexer.take_char(TokenKind::VerbatimString),
        }
    }
    state.previous = Previous::Operand;
}

fn regular_expression(lexer: &mut Lexer<'_>) -> bool {
    let line = lexer.nearby_line();
    let mut in_class = false;
    let mut escaped = false;
    let close = line.char_indices().skip(1).find(|(_, character)| {
        if std::mem::take(&mut escaped) {
            return false;
        }
        match character {
            '\\' => escaped = true,
            '[' => in_class = true,
            ']' => in_class = false,
            '/' => return !in_class,
            _ => {}
        }
        false
    });
    let Some((end, _)) = close else {
        return false;
    };
    let stop = lexer.position + end;
    lexer.take(TokenKind::SpecialString, 1);
    while lexer.position < stop {
        let rest = &lexer.source[lexer.position..stop];
        let length = match rest.chars().next() {
            Some('\\') => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
            Some('[') => {
                let mut escaped = false;
                rest.find(|character| {
                    let ends = character == ']' && !escaped;
                    escaped = character == '\\' && !escaped;
                    ends
                })
                .map_or(rest.len(), |index| index + 1)
            }
            Some('(') if rest.starts_with("(?") => 2,
            Some('{') => rest
                .find('}')
                .filter(|index| {
                    rest[1..*index]
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || byte == b',')
                })
                .map_or(0, |index| index + 1),
            Some('^' | '$' | '.' | '*' | '+' | '?' | '|' | '(' | ')') => 1,
            _ => 0,
        };
        if length == 0 {
            lexer.take_char(TokenKind::SpecialString);
        } else {
            lexer.take(TokenKind::SpecialChar, length);
        }
    }
    lexer.take(TokenKind::SpecialString, 1);
    lexer.take_span(TokenKind::SpecialString, |character| {
        character.is_ascii_alphabetic()
    });
    true
}

fn number(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let radix = match rest.as_bytes().get(1).map(u8::to_ascii_lowercase) {
        Some(b'x') if rest.starts_with('0') => 16,
        Some(b'o') if rest.starts_with('0') => 8,
        Some(b'b') if rest.starts_with('0') => 2,
        _ => 10,
    };
    let run = |start: usize, radix: u32| {
        start
            + rest[start..]
                .find(|character: char| !character.is_digit(radix) && character != '_')
                .unwrap_or(rest.len() - start)
    };
    if radix != 10 {
        return lexer.take(TokenKind::BaseN, run(2, radix));
    }
    let mut end = run(0, 10);
    let mut kind = TokenKind::Number;
    if end > 1 && rest.starts_with('0') && !rest[..end].contains(['8', '9']) {
        kind = TokenKind::BaseN;
    }
    if rest[end..].starts_with('.') {
        kind = TokenKind::Float;
        end = run(end + 1, 10);
    }
    if rest[end..].starts_with(['e', 'E']) {
        let sign = usize::from(rest[end + 1..].starts_with(['+', '-']));
        let exponent = run(end + 1 + sign, 10);
        if exponent > end + 1 + sign {
            kind = TokenKind::Float;
            end = exponent;
        }
    }
    lexer.take(kind, end);
}
