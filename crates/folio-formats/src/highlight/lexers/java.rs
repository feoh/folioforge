//! Java.
use super::{Lexer, TokenKind, Words, is_word_character, word_kind};

const WORDS: Words = &[
    (
        TokenKind::BuiltIn,
        &[
            "ActionEvent",
            "ActionListener",
            "Annotation",
            "ArithmeticException",
            "Array",
            "ArrayDeque",
            "ArrayIndexOutOfBoundsException",
            "ArrayList",
            "Arrays",
            "AssertionError",
            "AtomicInteger",
            "BigDecimal",
            "BigInteger",
            "BitSet",
            "Boolean",
            "BufferedReader",
            "Button",
            "Byte",
            "ByteBuffer",
            "Calendar",
            "Callable",
            "CharSequence",
            "Character",
            "Charset",
            "Class",
            "ClassCastException",
            "ClassLoader",
            "ClassNotFoundException",
            "CloneNotSupportedException",
            "Cloneable",
            "Closeable",
            "Collection",
            "Collections",
            "Color",
            "Comparable",
            "Comparator",
            "Compiler",
            "Component",
            "ConcurrentHashMap",
            "ConcurrentModificationException",
            "Connection",
            "Constructor",
            "CountDownLatch",
            "Date",
            "Deprecated",
            "Deque",
            "Double",
            "DriverManager",
            "Duration",
            "EOFException",
            "Enum",
            "EnumMap",
            "EnumSet",
            "Error",
            "Exception",
            "ExecutionException",
            "Executor",
            "ExecutorService",
            "Executors",
            "Field",
            "File",
            "FileNotFoundException",
            "FileReader",
            "Float",
            "Future",
            "Graphics",
            "HashMap",
            "HashSet",
            "Hashtable",
            "IOException",
            "IllegalArgumentException",
            "IllegalStateException",
            "IndexOutOfBoundsException",
            "InputMismatchException",
            "InputStream",
            "Integer",
            "InterruptedException",
            "Iterable",
            "Iterator",
            "JButton",
            "JFrame",
            "JPanel",
            "LinkageError",
            "LinkedHashMap",
            "LinkedList",
            "List",
            "ListIterator",
            "Locale",
            "Lock",
            "Long",
            "MalformedURLException",
            "Map",
            "Matcher",
            "Math",
            "Method",
            "NoSuchElementException",
            "NoSuchFieldException",
            "NoSuchMethodException",
            "NullPointerException",
            "Number",
            "NumberFormatException",
            "Object",
            "OutOfMemoryError",
            "OutputStream",
            "Override",
            "Package",
            "ParseException",
            "Pattern",
            "Point",
            "Predicate",
            "PreparedStatement",
            "PrintStream",
            "PriorityQueue",
            "Process",
            "ProcessBuilder",
            "Properties",
            "Queue",
            "Random",
            "Reader",
            "ResultSet",
            "Runnable",
            "Runtime",
            "RuntimeException",
            "SQLException",
            "Scanner",
            "SecurityException",
            "SecurityManager",
            "Semaphore",
            "Serializable",
            "Set",
            "Short",
            "Socket",
            "Stack",
            "StackOverflowError",
            "StackTraceElement",
            "Statement",
            "StrictMath",
            "String",
            "StringBuffer",
            "StringBuilder",
            "StringIndexOutOfBoundsException",
            "System",
            "Thread",
            "ThreadGroup",
            "ThreadLocal",
            "Throwable",
            "TimeUnit",
            "TimeoutException",
            "Timer",
            "TimerTask",
            "TreeMap",
            "TreeSet",
            "URI",
            "URISyntaxException",
            "URL",
            "UUID",
            "UnsupportedOperationException",
            "Vector",
            "VirtualMachineError",
            "Void",
            "Writer",
        ],
    ),
    (
        TokenKind::ControlFlow,
        &[
            "assert", "break", "case", "catch", "continue", "do", "else", "finally", "for", "goto",
            "if", "return", "switch", "throw", "try", "while", "yield",
        ],
    ),
    (
        TokenKind::Type,
        &[
            "boolean", "byte", "char", "const", "double", "final", "float", "int", "long", "short",
            "static", "var", "void",
        ],
    ),
    (
        TokenKind::Keyword,
        &[
            "abstract",
            "class",
            "default",
            "enum",
            "extends",
            "false",
            "implements",
            "import",
            "instanceof",
            "interface",
            "native",
            "new",
            "non-sealed",
            "null",
            "package",
            "permits",
            "private",
            "protected",
            "public",
            "record",
            "sealed",
            "strictfp",
            "super",
            "synchronized",
            "this",
            "throws",
            "transient",
            "true",
            "volatile",
        ],
    ),
];

pub(super) fn run(lexer: &mut Lexer<'_>) {
    let mut follows_dot = false;
    while let Some(character) = lexer.peek() {
        let was_dot = std::mem::take(&mut follows_dot);
        if lexer.starts_with("/**") && !lexer.starts_with("/**/") {
            documentation(lexer);
        } else if lexer.starts_with("/*") {
            lexer.comment(lexer.length_through(2, "*/"));
        } else if lexer.starts_with("//") {
            lexer.comment(lexer.line_length());
        } else if lexer.starts_with("\"\"\"") {
            string(lexer, "\"\"\"");
        } else if character == '"' {
            let is_format = ["format(", "printf("]
                .iter()
                .any(|call| lexer.source[..lexer.position].ends_with(call));
            let start = lexer.tokens.len();
            string(lexer, "\"");
            if is_format {
                mark_conversions(lexer, start);
            }
        } else if character == '\'' {
            character_literal(lexer);
        } else if character.is_ascii_digit()
            || (character == '.' && lexer.peek_at(1).is_some_and(|next| next.is_ascii_digit()))
        {
            number(lexer);
        } else if lexer.starts_with("...") {
            lexer.take(TokenKind::Keyword, 3);
        } else if character == '@' {
            let name = lexer.rest()[1..]
                .find(|character| !is_word_character(character))
                .unwrap_or(lexer.rest().len() - 1);
            lexer.take(
                if name == 0 {
                    TokenKind::Normal
                } else {
                    TokenKind::Attribute
                },
                1 + name,
            );
        } else if character.is_alphabetic() || matches!(character, '_' | '$') {
            word(lexer, was_dot);
        } else if "+-*/%=<>!&|^~?:;,.()[]{}".contains(character) {
            follows_dot = character == '.';
            lexer.take(TokenKind::Operator, 1);
        } else {
            lexer.take_char(TokenKind::Normal);
        }
    }
}

fn word(lexer: &mut Lexer<'_>, follows_dot: bool) {
    let length = if lexer.starts_with("non-sealed") {
        "non-sealed".len()
    } else {
        lexer.span(|character| is_word_character(character) || character == '$')
    };
    let word = &lexer.rest()[..length];
    let kind = if follows_dot {
        TokenKind::Function
    } else {
        word_kind(WORDS, word).unwrap_or(if lexer.next_visible(length) == Some('(') {
            TokenKind::Function
        } else {
            TokenKind::Normal
        })
    };
    lexer.take(kind, length);
    if follows_dot || !matches!(word, "import" | "package") {
        return;
    }
    let mut follows_word = word == "package";
    if !follows_word {
        lexer.take_span(TokenKind::Normal, |character| character == ' ');
        if lexer.starts_with("static ") {
            lexer.take(TokenKind::Keyword, "static".len());
            follows_word = true;
        }
    }
    let spaces = if follows_word {
        lexer.span(|character| character == ' ')
    } else {
        0
    };
    lexer.take(TokenKind::Import, spaces);
    while let Some(character) = lexer.peek() {
        if is_word_character(character) {
            lexer.take_span(TokenKind::Import, is_word_character);
        } else if matches!(character, '.' | '*') {
            lexer.take(TokenKind::Operator, 1);
        } else {
            return;
        }
    }
}

fn string(lexer: &mut Lexer<'_>, quote: &str) {
    lexer.take(TokenKind::String, quote.len());
    while let Some(character) = lexer.peek() {
        if lexer.starts_with(quote) {
            return lexer.take(TokenKind::String, quote.len());
        }
        match character {
            '\n' if quote.len() == 1 => return,
            '\n' => lexer.take(TokenKind::Normal, 1),
            '\\' => {
                let (kind, length) = escape(lexer.rest());
                lexer.take(kind, length);
            }
            _ => lexer.take_char(TokenKind::String),
        }
    }
}

/// Split the conversions of a format string from the text around them.
fn mark_conversions(lexer: &mut Lexer<'_>, start: usize) {
    for token in lexer.tokens.split_off(start) {
        let mut rest = token.text.as_str();
        while let Some(index) = rest.find('%').filter(|_| token.kind == TokenKind::String) {
            let length = rest[index + 1..]
                .find(|character: char| {
                    !character.is_ascii_digit()
                        && !matches!(
                            character,
                            '-' | '#' | '+' | ' ' | ',' | '(' | '.' | '$' | '<'
                        )
                })
                .map_or(rest.len(), |length| index + 1 + length);
            let end = length
                + rest[length..]
                    .chars()
                    .next()
                    .filter(|conversion| conversion.is_ascii_alphabetic() || *conversion == '%')
                    .map_or(0, char::len_utf8);
            super::super::push_token(&mut lexer.tokens, token.kind, &rest[..index]);
            super::super::push_token(&mut lexer.tokens, TokenKind::SpecialChar, &rest[index..end]);
            rest = &rest[end..];
        }
        super::super::push_token(&mut lexer.tokens, token.kind, rest);
    }
}

fn escape(text: &str) -> (TokenKind, usize) {
    let next = text[1..].chars().next();
    match next {
        Some('u') => {
            let digits = text
                .bytes()
                .skip(2)
                .take(4)
                .take_while(u8::is_ascii_hexdigit)
                .count();
            (TokenKind::SpecialChar, 2 + digits)
        }
        Some('b' | 'f' | 'n' | 'r' | 's' | 't' | '"' | '\'' | '\\' | '0') => {
            (TokenKind::SpecialChar, 2)
        }
        Some('\n') | None => (TokenKind::String, 1),
        Some(other) => (TokenKind::Error, 1 + other.len_utf8()),
    }
}

fn character_literal(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let content = match rest[1..].chars().next() {
        Some('\\') => escape(&rest[1..]).1,
        Some('\'') => return lexer.take(TokenKind::Error, 2),
        other => other.map_or(0, char::len_utf8),
    };
    if content > 0 && rest[1 + content..].starts_with('\'') {
        lexer.take(TokenKind::Character, content + 2);
    } else {
        lexer.take(TokenKind::Error, 1);
    }
}

fn number(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let lower = rest.get(..2).unwrap_or_default().to_ascii_lowercase();
    let is_hexadecimal = lower == "0x";
    let mut previous = ' ';
    let mut seen_exponent = false;
    let length = rest
        .find(|character: char| {
            let exponent = if is_hexadecimal { 'p' } else { 'e' };
            let continues = character.is_ascii_alphanumeric()
                || matches!(character, '_' | '.')
                || (matches!(character, '+' | '-') && previous.eq_ignore_ascii_case(&exponent));
            seen_exponent |= character.eq_ignore_ascii_case(&exponent);
            previous = character;
            !continues
        })
        .unwrap_or(rest.len());
    let text = &rest[..length];
    let is_float = text.contains('.')
        || seen_exponent
        || (!is_hexadecimal && lower != "0b" && text.ends_with(['f', 'F', 'd', 'D']));
    let kind = if is_float {
        TokenKind::Float
    } else if is_hexadecimal || lower == "0b" {
        TokenKind::BaseN
    } else if text.len() > 1 && text.starts_with('0') && !text.ends_with(['l', 'L']) {
        if text.contains(['8', '9']) {
            TokenKind::Error
        } else {
            TokenKind::BaseN
        }
    } else {
        TokenKind::Number
    };
    lexer.take(kind, length);
}

/// A documentation comment, whose text is markup.
pub(super) fn documentation(lexer: &mut Lexer<'_>) {
    let end = lexer.position + lexer.length_through(3, "*/");
    let mut in_inline_tag = false;
    let mut is_reference = false;
    lexer.take(TokenKind::Comment, 3);
    while lexer.position < end {
        let rest = &lexer.source[lexer.position..end];
        let character = rest.chars().next().unwrap_or(' ');
        let word = |start: usize| {
            rest[start..]
                .find(|character| !is_word_character(character))
                .unwrap_or(rest.len() - start)
        };
        if rest == "*/" {
            lexer.take(TokenKind::Comment, 2);
        } else if character == '*' && lexer.at_line_start() {
            lexer.take(TokenKind::Comment, 1);
        } else if rest.starts_with("{@") {
            let length = 2 + word(2);
            let is_code = matches!(&rest[2..length], "code" | "literal");
            in_inline_tag = !is_code;
            let length = if is_code {
                rest.find('}').map_or(length, |index| index + 1)
            } else {
                length
            };
            lexer.take(TokenKind::Annotation, length);
        } else if character == '}' && in_inline_tag {
            in_inline_tag = false;
            lexer.take(TokenKind::Annotation, 1);
        } else if character == '@' && word(1) > 0 {
            let length = 1 + word(1);
            let names_something = matches!(&rest[1..length], "param" | "throws" | "exception");
            is_reference = &rest[1..length] == "see";
            lexer.take(TokenKind::Annotation, length);
            if names_something && rest[length..].starts_with(' ') {
                lexer.take(TokenKind::Comment, 1);
                let name = lexer.source[lexer.position..end]
                    .find(char::is_whitespace)
                    .unwrap_or(end - lexer.position);
                lexer.take(TokenKind::Annotation, name);
                let follows = lexer.starts_with(" ");
                lexer.take(TokenKind::Comment, usize::from(follows));
            }
        } else if character == '<' {
            tag(lexer, end);
        } else if character == '&' {
            match rest.find(';').filter(|length| *length < 12) {
                Some(length) => lexer.take(TokenKind::Number, length + 1),
                None => lexer.take(TokenKind::Normal, 1),
            }
        } else if character == '.' && rest[1..].starts_with(' ') && !in_inline_tag {
            let before_tag = rest[2..].starts_with(['@', '{']);
            lexer.take(TokenKind::Comment, if before_tag { 1 } else { 2 });
        } else if let Some(alert) = is_word_character(character)
            .then(|| {
                super::ALERTS
                    .iter()
                    .find(|alert| **alert == &rest[..word(0)])
            })
            .flatten()
        {
            lexer.take(TokenKind::Alert, alert.len());
        } else if is_word_character(character) {
            lexer.take(TokenKind::Normal, word(0));
        } else if character.is_whitespace() || matches!(character, '(' | ')' | ',' | '-') {
            lexer.take_char(TokenKind::Normal);
        } else if (in_inline_tag || is_reference) && matches!(character, '#' | '.') {
            lexer.take(TokenKind::Annotation, 1);
        } else {
            lexer.take_char(TokenKind::Comment);
        }
    }
}

/// An HTML tag inside documentation.
fn tag(lexer: &mut Lexer<'_>, end: usize) {
    let rest = &lexer.source[lexer.position..end];
    let open = if rest.starts_with("</") { 2 } else { 1 };
    let name = rest[open..]
        .find(|character: char| !character.is_ascii_alphanumeric())
        .unwrap_or(rest.len() - open);
    if name == 0 {
        return lexer.take(TokenKind::Comment, open);
    }
    lexer.take(TokenKind::Type, open);
    lexer.take(TokenKind::Keyword, name);
    while lexer.position < end {
        let rest = &lexer.source[lexer.position..end];
        match rest.chars().next() {
            Some('>') => return lexer.take(TokenKind::Type, 1),
            Some('=') => lexer.take(TokenKind::Operator, 1),
            Some('"') => {
                let length = rest[1..].find('"').map_or(rest.len(), |index| index + 2);
                lexer.take(TokenKind::String, length);
            }
            Some('\n' | '<') | None => return,
            Some(_) => {
                let length = rest.find(['>', '=', '"', '\n', '<']).unwrap_or(rest.len());
                lexer.take(TokenKind::Other, length);
            }
        }
    }
}
