use super::{Lexer, TokenKind, contains};

const KEYWORDS: &[&str] = &[
    "case", "class", "data", "deriving", "do", "else", "family", "forall", "if", "import", "in",
    "infixl", "infixr", "instance", "let", "module", "newtype", "of", "pattern", "then", "type",
    "where",
];
const FUNCTIONS: &[&str] = &[
    "abs",
    "acos",
    "acosh",
    "all",
    "and",
    "any",
    "appendFile",
    "asTypeOf",
    "asin",
    "asinh",
    "atan",
    "atan2",
    "atanh",
    "break",
    "ceiling",
    "compare",
    "concat",
    "concatMap",
    "const",
    "cos",
    "cosh",
    "curry",
    "cycle",
    "decodeFloat",
    "div",
    "divMod",
    "drop",
    "dropWhile",
    "either",
    "elem",
    "encodeFloat",
    "enumFrom",
    "enumFromThen",
    "enumFromThenTo",
    "enumFromTo",
    "error",
    "even",
    "exp",
    "exponent",
    "fail",
    "filter",
    "flip",
    "floatDigits",
    "floatRadix",
    "floatRange",
    "floor",
    "fmap",
    "foldMap",
    "foldl",
    "foldl1",
    "foldr",
    "foldr1",
    "fromEnum",
    "fromInteger",
    "fromIntegral",
    "fromRational",
    "fst",
    "gcd",
    "getChar",
    "getContents",
    "getLine",
    "head",
    "id",
    "init",
    "interact",
    "ioError",
    "isDenormalized",
    "isIEEE",
    "isInfinite",
    "isNaN",
    "isNegativeZero",
    "iterate",
    "last",
    "lcm",
    "length",
    "lex",
    "lines",
    "log",
    "logBase",
    "lookup",
    "map",
    "mapM",
    "mapM_",
    "mappend",
    "max",
    "maxBound",
    "maximum",
    "maybe",
    "mconcat",
    "mempty",
    "min",
    "minBound",
    "minimum",
    "mod",
    "negate",
    "not",
    "notElem",
    "null",
    "odd",
    "or",
    "otherwise",
    "pi",
    "pred",
    "print",
    "product",
    "properFraction",
    "pure",
    "putChar",
    "putStr",
    "putStrLn",
    "quot",
    "quotRem",
    "read",
    "readFile",
    "readIO",
    "readList",
    "readLn",
    "readParen",
    "reads",
    "readsPrec",
    "realToFrac",
    "recip",
    "rem",
    "repeat",
    "replicate",
    "return",
    "reverse",
    "round",
    "scaleFloat",
    "scanl",
    "scanl1",
    "scanr",
    "scanr1",
    "seq",
    "sequence",
    "sequence_",
    "show",
    "showChar",
    "showList",
    "showParen",
    "showString",
    "shows",
    "showsPrec",
    "significand",
    "signum",
    "sin",
    "sinh",
    "snd",
    "sort",
    "span",
    "splitAt",
    "sqrt",
    "subtract",
    "succ",
    "sum",
    "tail",
    "take",
    "takeWhile",
    "tan",
    "tanh",
    "toEnum",
    "toInteger",
    "toRational",
    "traverse",
    "truncate",
    "uncurry",
    "undefined",
    "unlines",
    "until",
    "unwords",
    "unzip",
    "unzip3",
    "userError",
    "words",
    "writeFile",
    "zip",
    "zip3",
    "zipWith",
    "zipWith3",
];

/// Names from the libraries that do not qualify what follows them.
const LIBRARY_TYPES: &[&str] = &[
    "Applicative",
    "Bool",
    "Bounded",
    "ByteString",
    "Char",
    "Double",
    "EQ",
    "Either",
    "Enum",
    "Eq",
    "False",
    "FilePath",
    "Float",
    "Floating",
    "Foldable",
    "Fractional",
    "Functor",
    "GT",
    "IO",
    "IOError",
    "Int",
    "Integer",
    "Integral",
    "Ix",
    "Just",
    "LT",
    "Left",
    "Maybe",
    "Monad",
    "Monoid",
    "Nothing",
    "Num",
    "Ord",
    "Ordering",
    "Ratio",
    "Rational",
    "Read",
    "ReadS",
    "Real",
    "RealFloat",
    "RealFrac",
    "Right",
    "Show",
    "ShowS",
    "String",
    "Traversable",
    "True",
    "Word",
];

const OPERATORS: &str = "!#$%&*+./<=>?@\\^|-~:";

fn is_name(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '\'')
}

pub(super) fn run(lexer: &mut Lexer<'_>) {
    let mut in_import = false;
    while let Some(character) = lexer.peek() {
        if character == '\n' {
            in_import = false;
        }
        if let Some(length) = signature_length(lexer).filter(|_| !in_import) {
            lexer.take(TokenKind::Other, length);
        } else if lexer.starts_with("{-#") {
            let length = block_comment_length(lexer.rest());
            lexer.take(TokenKind::Other, length);
        } else if lexer.starts_with("{-") {
            let length = block_comment_length(lexer.rest());
            lexer.comment(length);
        } else if character == '#' && lexer.at_line_start() {
            let length = lexer.line_length();
            lexer.take(TokenKind::Preprocessor, length);
        } else if character == '"' {
            string(lexer);
        } else if let Some(length) = character_length(lexer) {
            lexer.take(TokenKind::Character, length);
        } else if character.is_ascii_digit() {
            number(lexer);
        } else if character.is_alphabetic() || character == '_' {
            name(lexer, &mut in_import);
        } else if character == '`' {
            let length = lexer.rest()[1..].find(['`', '\n']);
            match length {
                Some(length) if lexer.rest()[1 + length..].starts_with('`') => {
                    lexer.take(TokenKind::Other, length + 2);
                }
                _ => lexer.take_char(TokenKind::Normal),
            }
        } else if OPERATORS.contains(character) {
            operator(lexer, in_import);
        } else {
            lexer.take_char(TokenKind::Normal);
        }
    }
}

/// Length of `::` with the declared name and the white space before it. The
/// name can be missing.
fn signature_length(lexer: &Lexer<'_>) -> Option<usize> {
    let rest = lexer.rest();
    let is_space = |character: char| matches!(character, ' ' | '\t');
    if rest.starts_with(is_space) && lexer.previous().is_some_and(is_space) {
        // The answer is the same as for the space before.
        return None;
    }
    let declared = rest.trim_start_matches(is_space);
    let name = if declared.starts_with(|first: char| first.is_ascii_lowercase() || first == '_') {
        declared
            .find(|character| !is_name(character))
            .unwrap_or(declared.len())
    } else if let Some(operator) = declared.strip_prefix('(') {
        let length = operator
            .find(|character| !OPERATORS.contains(character))
            .filter(|length| *length > 0)?;
        operator[length..].starts_with(')').then_some(length + 2)?
    } else {
        0
    };
    let after = declared[name..].trim_start_matches(is_space);
    let marker = after.strip_prefix("::")?;
    let is_declaration = match marker.chars().next() {
        None | Some('\n') => name > 0,
        Some(next) => !OPERATORS.contains(next),
    };
    is_declaration.then_some(rest.len() - marker.len())
}

fn block_comment_length(source: &str) -> usize {
    let mut depth = 0_usize;
    let mut position = 0;
    while let Some(found) = source[position..].find(['{', '-']) {
        position += found;
        if source[position..].starts_with("{-") {
            depth += 1;
            position += 2;
        } else if source[position..].starts_with("-}") {
            depth = depth.saturating_sub(1);
            position += 2;
            if depth == 0 {
                return position;
            }
        } else {
            position += 1;
        }
    }
    source.len()
}

fn string(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let mut length = 1;
    let mut characters = rest.char_indices().skip(1);
    while let Some((index, character)) = characters.next() {
        length = index + character.len_utf8();
        match character {
            '"' => break,
            '\\' => {
                if let Some((index, escaped)) = characters.next() {
                    length = index + escaped.len_utf8();
                }
            }
            _ => {}
        }
    }
    lexer.take(TokenKind::String, length);
}

fn character_length(lexer: &Lexer<'_>) -> Option<usize> {
    let body = lexer.rest().strip_prefix('\'')?;
    let first = body.chars().next()?;
    if first == '\\' {
        let escaped = body[1..].chars().next()?.len_utf8();
        let end = body[1 + escaped..].find(['\'', '\n'])?;
        return body[1 + escaped + end..]
            .starts_with('\'')
            .then_some(3 + escaped + end);
    }
    (first != '\'' && body[first.len_utf8()..].starts_with('\'')).then(|| first.len_utf8() + 2)
}

fn number(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let digits = |from: usize| rest[from..].bytes().take_while(u8::is_ascii_digit).count();
    let hexadecimal = rest
        .strip_prefix("0x")
        .or_else(|| rest.strip_prefix("0X"))
        .map_or(0, |body| {
            body.bytes().take_while(u8::is_ascii_hexdigit).count()
        });
    let octal = rest
        .strip_prefix("0o")
        .or_else(|| rest.strip_prefix("0O"))
        .map_or(0, |body| {
            body.bytes()
                .take_while(|byte| matches!(byte, b'0'..=b'7'))
                .count()
        });
    if hexadecimal + octal > 0 {
        return lexer.take(TokenKind::BaseN, 2 + hexadecimal.max(octal));
    }
    let mut end = digits(0);
    let mut kind = TokenKind::Number;
    if rest[end..].starts_with('.') && digits(end + 1) > 0 {
        kind = TokenKind::Float;
        end += 1 + digits(end + 1);
    }
    if rest[end..].starts_with(['e', 'E']) {
        let sign = usize::from(rest[end + 1..].starts_with(['+', '-']));
        if digits(end + 1 + sign) > 0 {
            kind = TokenKind::Float;
            end += 1 + sign + digits(end + 1 + sign);
        }
    }
    lexer.take(kind, end);
}

fn name(lexer: &mut Lexer<'_>, in_import: &mut bool) {
    let rest = lexer.rest();
    let mut length = 0;
    let mut last = 0;
    let first = rest
        .find(|character| !is_name(character))
        .unwrap_or(rest.len());
    if !*in_import && contains(LIBRARY_TYPES, &rest[..first]) {
        return lexer.take(TokenKind::Type, first);
    }
    // A qualified name is one token.
    loop {
        let part = rest[last..]
            .find(|character| !is_name(character))
            .unwrap_or(rest.len() - last);
        length = last + part.max(length - last);
        let is_module = rest[last..].starts_with(char::is_uppercase);
        let continues = rest[length..].strip_prefix('.').is_some_and(|after| {
            after.starts_with(|first: char| first.is_alphabetic() || first == '_')
        });
        if !is_module || !continues {
            break;
        }
        last = length + 1;
        length = last;
    }
    // An operator takes the module that qualifies it, except in an import.
    let symbols = rest[length..]
        .find(|character| !OPERATORS.contains(character))
        .unwrap_or(rest.len() - length);
    if !*in_import
        && rest[last..].starts_with(char::is_uppercase)
        && rest[length..].starts_with('.')
        && symbols > 1
    {
        return lexer.take(TokenKind::Operator, length + symbols);
    }
    let word = &rest[..length];
    let is_qualified = last > 0;
    let kind = if rest[last..].starts_with(char::is_uppercase) {
        TokenKind::Type
    } else if is_qualified {
        TokenKind::Normal
    } else if contains(KEYWORDS, word)
        || (*in_import && matches!(word, "qualified" | "as" | "hiding"))
    {
        *in_import |= word == "import";
        TokenKind::Keyword
    } else if contains(FUNCTIONS, word) && !*in_import {
        TokenKind::Function
    } else {
        TokenKind::Normal
    };
    lexer.take(kind, length);
}

fn operator(lexer: &mut Lexer<'_>, in_import: bool) {
    let length = lexer.span(|character| OPERATORS.contains(character));
    let operator = &lexer.rest()[..length];
    if length >= 2 && operator.bytes().all(|byte| byte == b'-') {
        let length = lexer.line_length();
        return lexer.comment(length);
    }
    let kind = match operator {
        "::" if in_import => TokenKind::Operator,
        "=" | "->" | "<-" | "=>" | "::" => TokenKind::Other,
        _ => TokenKind::Operator,
    };
    lexer.take(kind, length);
}
