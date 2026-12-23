//! SQL.
use super::{Lexer, TokenKind, Words, is_word_character, word_kind};

const WORDS: Words = &[
    (
        TokenKind::ControlFlow,
        &[
            "begin", "case", "else", "elsif", "end", "for", "if", "loop", "then", "when", "while",
        ],
    ),
    (
        TokenKind::Type,
        &[
            "array",
            "bfile",
            "blob",
            "boolean",
            "char",
            "character",
            "clob",
            "date",
            "day",
            "decimal",
            "double",
            "float",
            "int",
            "integer",
            "interval",
            "lob",
            "long",
            "month",
            "nchar",
            "number",
            "numeric",
            "nvarchar",
            "object",
            "precision",
            "raw",
            "real",
            "record",
            "rowid",
            "second",
            "smallint",
            "time",
            "timestamp",
            "varchar",
            "varchar2",
            "varying",
            "xmltype",
            "year",
            "zone",
        ],
    ),
    (
        TokenKind::Function,
        &[
            "abs",
            "acos",
            "ascii",
            "asin",
            "atan",
            "avg",
            "cast",
            "ceil",
            "chr",
            "coalesce",
            "collect",
            "concat",
            "convert",
            "cos",
            "count",
            "current_date",
            "current_timestamp",
            "decode",
            "dense_rank",
            "dump",
            "exp",
            "extract",
            "first",
            "first_value",
            "floor",
            "greatest",
            "grouping",
            "initcap",
            "instr",
            "lag",
            "last",
            "last_value",
            "lead",
            "least",
            "length",
            "ln",
            "log",
            "lower",
            "lpad",
            "ltrim",
            "max",
            "min",
            "mod",
            "ntile",
            "nullif",
            "nvl",
            "power",
            "rank",
            "regexp_replace",
            "round",
            "row_number",
            "rpad",
            "rtrim",
            "sign",
            "sin",
            "sqrt",
            "stddev",
            "substr",
            "sum",
            "sysdate",
            "tan",
            "to_char",
            "to_date",
            "to_number",
            "translate",
            "trim",
            "trunc",
            "uid",
            "upper",
            "user",
            "value",
            "variance",
        ],
    ),
    (
        TokenKind::Keyword,
        &[
            "access",
            "account",
            "add",
            "admin",
            "after",
            "all",
            "alter",
            "analyze",
            "and",
            "any",
            "archive",
            "as",
            "asc",
            "at",
            "audit",
            "authorization",
            "before",
            "between",
            "block",
            "body",
            "break",
            "bulk",
            "by",
            "cache",
            "call",
            "cascade",
            "change",
            "check",
            "close",
            "cluster",
            "column",
            "comment",
            "commit",
            "compress",
            "compute",
            "connect",
            "constant",
            "constraint",
            "constraints",
            "continue",
            "create",
            "cross",
            "cube",
            "current",
            "cursor",
            "cycle",
            "database",
            "declare",
            "default",
            "deferrable",
            "delete",
            "desc",
            "disable",
            "distinct",
            "drop",
            "each",
            "enable",
            "escape",
            "except",
            "exception",
            "exec",
            "execute",
            "exists",
            "explain",
            "false",
            "filter",
            "following",
            "foreign",
            "from",
            "full",
            "function",
            "global",
            "grant",
            "group",
            "hash",
            "having",
            "hour",
            "id",
            "identified",
            "immediate",
            "in",
            "increment",
            "index",
            "inner",
            "insert",
            "instead",
            "intersect",
            "into",
            "is",
            "join",
            "key",
            "kill",
            "left",
            "level",
            "like",
            "limit",
            "local",
            "lock",
            "materialized",
            "merge",
            "minus",
            "minute",
            "mode",
            "modify",
            "natural",
            "new",
            "next",
            "no",
            "nocache",
            "nologging",
            "not",
            "null",
            "nulls",
            "of",
            "offline",
            "old",
            "on",
            "online",
            "only",
            "open",
            "option",
            "or",
            "order",
            "out",
            "outer",
            "over",
            "package",
            "parallel",
            "partition",
            "password",
            "percent",
            "plan",
            "preceding",
            "primary",
            "prior",
            "privileges",
            "procedure",
            "public",
            "random",
            "range",
            "read",
            "references",
            "referencing",
            "refresh",
            "rename",
            "replace",
            "restrict",
            "return",
            "returning",
            "reverse",
            "revoke",
            "right",
            "role",
            "rollback",
            "rollup",
            "row",
            "rownum",
            "rows",
            "savepoint",
            "schema",
            "select",
            "sequence",
            "session",
            "set",
            "share",
            "some",
            "start",
            "statistics",
            "storage",
            "synonym",
            "system",
            "table",
            "tables",
            "tablespace",
            "temporary",
            "to",
            "transaction",
            "trigger",
            "true",
            "truncate",
            "type",
            "unbounded",
            "union",
            "unique",
            "unlock",
            "until",
            "update",
            "use",
            "using",
            "validate",
            "values",
            "view",
            "whenever",
            "where",
            "with",
            "without",
            "work",
            "write",
        ],
    ),
];

pub(super) fn run(lexer: &mut Lexer<'_>) {
    while let Some(character) = lexer.peek() {
        let is_remark = matches!(character, 'r' | 'R')
            && lexer.word().eq_ignore_ascii_case("rem")
            && lexer.at_line_start();
        if lexer.starts_with("--") || is_remark {
            lexer.comment(lexer.line_length());
        } else if lexer.starts_with("/*") {
            lexer.comment(lexer.length_through(2, "*/"));
        } else if character == '\'' {
            string(lexer);
        } else if character == '"' {
            lexer.take(TokenKind::Other, lexer.length_through(1, "\""));
        } else if character.is_ascii_digit()
            || (character == '.' && lexer.peek_at(1).is_some_and(|next| next.is_ascii_digit()))
        {
            number(lexer);
        } else if character.is_alphabetic() || character == '_' {
            let word = lexer.word();
            let kind = word_kind(WORDS, &word.to_ascii_lowercase()).unwrap_or(TokenKind::Normal);
            lexer.take(kind, word.len());
        } else if matches!(character, ':' | '&')
            && lexer.peek_at(1).is_some_and(|next| next.is_alphabetic())
        {
            let name = lexer.rest()[1..]
                .find(|character| !is_word_character(character))
                .unwrap_or(lexer.rest().len() - 1);
            lexer.take(TokenKind::Character, 1 + name);
        } else if character == '$' {
            lexer.take_span(TokenKind::Normal, |character| {
                is_word_character(character) || character == '$'
            });
        } else if lexer.starts_with(":=") || lexer.starts_with("||") || lexer.starts_with("=>") {
            lexer.take(TokenKind::Operator, 2);
        } else if "+-*/<>=".contains(character) || lexer.starts_with("!=") {
            lexer.take(TokenKind::Operator, 1);
        } else {
            lexer.take_char(TokenKind::Normal);
        }
    }
}

fn string(lexer: &mut Lexer<'_>) {
    lexer.take(TokenKind::String, 1);
    while let Some(character) = lexer.peek() {
        if lexer.starts_with("''") {
            lexer.take(TokenKind::Character, 2);
        } else if character == '&' && lexer.peek_at(1).is_some_and(char::is_alphabetic) {
            let name = lexer.rest()[1..]
                .find(|character| !is_word_character(character))
                .unwrap_or(lexer.rest().len() - 1);
            lexer.take(TokenKind::Character, 1 + name);
        } else if character == '\'' {
            return lexer.take(TokenKind::String, 1);
        } else if character == '\n' {
            lexer.take(TokenKind::Normal, 1);
        } else {
            lexer.take_char(TokenKind::String);
        }
    }
}

fn number(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let digits = |start: usize| {
        rest.bytes()
            .skip(start)
            .take_while(u8::is_ascii_digit)
            .count()
    };
    if rest.starts_with("0x") || rest.starts_with("0X") {
        return lexer.take_span(TokenKind::BaseN, |character| {
            character.is_ascii_hexdigit() || matches!(character, 'x' | 'X')
        });
    }
    let mut length = digits(0);
    let mut kind = TokenKind::Number;
    if rest[length..].starts_with('.') {
        kind = TokenKind::Float;
        length += 1 + digits(length + 1);
    }
    if kind == TokenKind::Float && rest[length..].starts_with(['e', 'E']) {
        let sign = usize::from(rest[length + 1..].starts_with(['+', '-']));
        let exponent = digits(length + 1 + sign);
        if exponent > 0 {
            kind = TokenKind::Float;
            length += 1 + sign + exponent;
        }
    }
    lexer.take(kind, length);
    lexer.take_span(TokenKind::Normal, is_word_character);
}
