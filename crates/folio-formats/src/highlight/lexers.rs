//! Hand-written lexers for languages whose token classes the generic grammars
//! get wrong. They cover everyday code and always keep every source byte.

use super::tokenizer::CommentMarks;
use super::{Token, TokenKind};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

mod ada;
mod bash;
mod basic;
mod build;
mod c;
mod cmake;
mod coldfusion;
mod config;
mod css;
mod curly;
mod diff;
mod doxygen;
mod functional;
mod go;
mod haskell;
mod html;
mod idl;
mod java;
mod javascript;
mod jira;
mod json;
mod latex;
mod lua;
mod make;
mod mediawiki;
mod ml;
mod numeric;
mod objects;
mod opencl;
mod perl;
mod php;
mod postscript;
mod python;
mod r;
mod rest;
mod ruby;
mod rust;
mod sed;
mod sgml;
mod shell;
mod sql;
mod table;
mod toml;
mod xml;
mod yaml;
mod zig;

/// Whether a language has a lexer here.
pub(super) fn is_known(language: &str) -> bool {
    tokenize(language, "").is_some()
}

/// Tokens for a language by its reference name, if it has a lexer here.
pub(super) fn tokenize(language: &str, source: &str) -> Option<Vec<Token>> {
    let comments = Rc::new(RefCell::new(CommentMarks::new(source.len())));
    lex(language, source, Before::default(), comments).map(|(tokens, _)| tokens)
}

/// What comes before the code on its first line.
#[derive(Clone, Copy)]
pub(super) struct Before {
    pub(super) length: usize,
    /// Whether it is only white space.
    pub(super) is_blank: bool,
}

impl Default for Before {
    fn default() -> Self {
        Self {
            length: 0,
            is_blank: true,
        }
    }
}

/// The same for code in a line, with the strings, comments and other parts in which
/// only rules of their own count, in order. Only lexers that stand for a definition
/// which is not bundled tell of all of them. The source begins with what comes before
/// the code on its line, which can matter to rules.
pub(super) fn lex(
    language: &str,
    source: &str,
    before: Before,
    comments: Rc<RefCell<CommentMarks>>,
) -> Option<(Vec<Token>, Vec<Range<usize>>)> {
    let mut lexer = Lexer::new(source, comments);
    lexer.position = before.length;
    lexer.line_start.set((before.length, before.is_blank));
    match language {
        "bash" => bash::run(&mut lexer),
        "c" => c::run(&mut lexer, false),
        "c++" | "iso c++" => c::run(&mut lexer, true),
        "css" => css::run(&mut lexer),
        "diff" => diff::run(&mut lexer),
        "go" => go::run(&mut lexer),
        "haskell" => haskell::run(&mut lexer),
        "html" => html::run(&mut lexer),
        "java" => java::run(&mut lexer),
        "javascript" => javascript::run(&mut lexer, false),
        "json" => json::run(&mut lexer),
        "latex" => latex::run(&mut lexer),
        "lua" => lua::run(&mut lexer),
        "makefile" => make::run(&mut lexer),
        "perl" => perl::run(&mut lexer),
        "php" => php::run(&mut lexer, php::Start::Code),
        "php page" => php::run(&mut lexer, php::Start::BorrowedPage),
        "php start" => php::run(&mut lexer, php::Start::MovedTo),
        "php source" => php::run(&mut lexer, php::Start::BorrowedCode),
        "python" => python::run(&mut lexer),
        "r script" => r::run(&mut lexer),
        "ruby" => ruby::run(&mut lexer),
        "rust" => rust::run(&mut lexer),
        "sql" => sql::run(&mut lexer),
        "toml" => toml::run(&mut lexer),
        "xml" => xml::run(&mut lexer),
        "yaml" => yaml::run(&mut lexer),
        "typescript" => javascript::run(&mut lexer, true),
        "c#" => table::run(&mut lexer, &curly::CSHARP),
        "cmake" => cmake::run(&mut lexer),
        "dockerfile" => table::run(&mut lexer, &build::DOCKERFILE),
        "kotlin" => table::run(&mut lexer, &curly::KOTLIN),
        "powershell" => table::run(&mut lexer, &shell::POWERSHELL),
        "scala" => table::run(&mut lexer, &curly::SCALA),
        "swift" => table::run(&mut lexer, &curly::SWIFT),
        "clojure" => table::run(&mut lexer, &functional::CLOJURE),
        "common lisp" => table::run(&mut lexer, &functional::COMMON_LISP),
        "dart" => table::run(&mut lexer, &objects::DART),
        "elixir" => table::run(&mut lexer, &functional::ELIXIR),
        "erlang" => table::run(&mut lexer, &functional::ERLANG),
        "groovy" => table::run(&mut lexer, &objects::GROOVY),
        "julia" => table::run(&mut lexer, &numeric::JULIA),
        "matlab" => table::run(&mut lexer, &numeric::MATLAB),
        "objective-c" => table::run(&mut lexer, &objects::OBJECTIVE_C),
        "octave" => table::run(&mut lexer, &numeric::OCTAVE),
        "scheme" => table::run(&mut lexer, &functional::SCHEME),
        "awk" => table::run(&mut lexer, &shell::AWK),
        "fsharp" => table::run(&mut lexer, &ml::FSHARP),
        "graphql" => table::run(&mut lexer, &config::GRAPHQL),
        "ini files" => table::run(&mut lexer, &config::INI),
        "monobasic" => table::run(&mut lexer, &basic::MONOBASIC),
        "nix" => table::run(&mut lexer, &config::NIX),
        "objective caml" => table::run(&mut lexer, &ml::OCAML),
        "protobuf" => table::run(&mut lexer, &config::PROTOBUF),
        "sed" => sed::run(&mut lexer),
        "terraform" => table::run(&mut lexer, &config::TERRAFORM),
        "zig" => table::run(&mut lexer, &zig::ZIG),
        ".desktop" | ".desktop start" => table::run(&mut lexer, &config::DESKTOP),
        "ada" => table::run(&mut lexer, &ada::ADA),
        "coldfusion" => table::run(&mut lexer, &coldfusion::COLDFUSION),
        "debiancontrol" => table::run(&mut lexer, &config::DEBIAN_CONTROL),
        "idl" => table::run(&mut lexer, &idl::IDL),
        "jira" => table::run(&mut lexer, &jira::JIRA),
        "mediawiki" => table::run(&mut lexer, &mediawiki::MEDIAWIKI),
        "opencl" => table::run(&mut lexer, &opencl::OPENCL),
        "postscript" => table::run(&mut lexer, &postscript::POSTSCRIPT),
        "restructuredtext" => table::run(&mut lexer, &rest::REST),
        "scilab" => table::run(&mut lexer, &numeric::SCILAB),
        "sgml" => table::run(&mut lexer, &sgml::SGML),
        _ => return None,
    }
    Some((lexer.tokens, lexer.enclosed))
}

/// Words that stand out in comments.
const ALERTS: &[&str] = &[
    "ALERT",
    "ATTENTION",
    "BUG",
    "CAUTION",
    "DANGER",
    "DEPRECATED",
    "FIXME",
    "HACK",
    "NOLINT",
    "NOQA",
    "NOTE",
    "NOTICE",
    "SECURITY",
    "TASK",
    "TBD",
    "TEST",
    "TESTING",
    "TODO",
    "WARNING",
    "###",
];

/// Tags of SPDX, which stand out in comments.
const LICENSE_TAGS: &[&str] = &[
    "SPDX-FileContributor:",
    "SPDX-FileCopyrightText:",
    "SPDX-License-Identifier:",
    "SPDX-LicenseInfoInFile:",
];

/// The words of a language by the kind of token they are, each list sorted.
type Words = &'static [(TokenKind, &'static [&'static str])];

fn word_kind(words: Words, word: &str) -> Option<TokenKind> {
    debug_assert!(words.iter().all(|(_, list)| list.is_sorted()));
    words
        .iter()
        .find(|(_, list)| list.binary_search(&word).is_ok())
        .map(|(kind, _)| *kind)
}

/// Whether this character of a comment parts words.
fn parts_words(character: char) -> bool {
    character.is_whitespace() || table::SEPARATORS.contains(character)
}

/// Whether this character may stand before the settings for the editor Kate.
fn parts_settings(character: char) -> bool {
    parts_words(character) && !"*+-:\u{a0}".contains(character)
}

/// Whether this character may stand next to a tag of SPDX.
fn parts_tags(character: char) -> bool {
    parts_words(character) && !"-.:\u{a0}".contains(character)
}

pub(super) fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

struct Lexer<'s> {
    source: &'s str,
    position: usize,
    tokens: Vec<Token>,
    /// The parts that `lex` tells of.
    enclosed: Vec<Range<usize>>,
    /// Where the line that was last measured ends, which keeps a long line from
    /// being scanned again for every token.
    line_end: std::cell::Cell<Option<usize>>,
    /// The last position asked about in `at_line_start`, and the answer.
    line_start: std::cell::Cell<(usize, bool)>,
    comments: Rc<RefCell<CommentMarks>>,
}

impl<'s> Lexer<'s> {
    fn new(source: &'s str, comments: Rc<RefCell<CommentMarks>>) -> Self {
        Self {
            source,
            position: 0,
            tokens: Vec::new(),
            enclosed: Vec::new(),
            line_end: std::cell::Cell::new(None),
            line_start: std::cell::Cell::new((0, true)),
            comments,
        }
    }

    /// A lexer for a part of the same code.
    fn inner<'t>(&self, source: &'t str) -> Lexer<'t> {
        Lexer::new(source, self.comments.clone())
    }

    fn rest(&self) -> &'s str {
        &self.source[self.position..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn starts_with(&self, text: &str) -> bool {
        self.rest().starts_with(text)
    }

    /// Take `length` bytes as one token.
    fn take(&mut self, kind: TokenKind, length: usize) {
        let text = &self.rest()[..length];
        super::push_token(&mut self.tokens, kind, text);
        self.position += length;
    }

    /// Note that what was taken since `start` is one string, comment or the like.
    fn enclose(&mut self, start: usize) {
        while self.enclosed.last().is_some_and(|last| last.start >= start) {
            self.enclosed.pop();
        }
        self.enclosed.push(start..self.position);
    }

    fn take_char(&mut self, kind: TokenKind) {
        self.take(kind, self.peek().map_or(0, char::len_utf8));
    }

    /// Length of the longest prefix whose characters all match.
    fn span(&self, matches: impl Fn(char) -> bool) -> usize {
        let rest = self.rest();
        rest.find(|character| !matches(character))
            .unwrap_or(rest.len())
    }

    fn take_span(&mut self, kind: TokenKind, matches: impl Fn(char) -> bool) {
        self.take(kind, self.span(matches));
    }

    /// The character at a byte offset from the position.
    fn peek_at(&self, offset: usize) -> Option<char> {
        self.rest().get(offset..)?.chars().next()
    }

    /// The first character after `offset` bytes that is not a space.
    fn next_visible(&self, offset: usize) -> Option<char> {
        self.rest()
            .get(offset..)?
            .chars()
            .find(|character| !character.is_whitespace())
    }

    /// Bytes up to and including the end of `close`, or the rest of the source.
    fn length_through(&self, open: usize, close: &str) -> usize {
        let rest = self.rest();
        rest[open..]
            .find(close)
            .map_or(rest.len(), |index| open + index + close.len())
    }

    fn word(&self) -> &'s str {
        let length = self.span(is_word_character);
        &self.rest()[..length]
    }

    /// Whether only white space precedes the position on its line.
    fn at_line_start(&self) -> bool {
        let (known, was_start) = self.line_start.get();
        let since = &self.source[known..self.position];
        let is_start = match since.rfind('\n') {
            Some(line_end) => since[line_end..].chars().all(char::is_whitespace),
            None => was_start && since.chars().all(char::is_whitespace),
        };
        self.line_start.set((self.position, is_start));
        is_start
    }

    fn previous(&self) -> Option<char> {
        self.source[..self.position].chars().next_back()
    }

    fn line_length(&self) -> usize {
        let end = self
            .line_end
            .get()
            .filter(|end| *end >= self.position)
            .unwrap_or_else(|| self.position + self.span(|character| character != '\n'));
        self.line_end.set(Some(end));
        end - self.position
    }

    /// The rest of the line, cut off where no real token would still be open. A
    /// search that fails must not cost the whole of a long line every time.
    fn nearby_line(&self) -> &'s str {
        cut(&self.rest()[..self.line_length()])
    }

    /// The rest of the source, cut off likewise.
    fn nearby(&self) -> &'s str {
        cut(self.rest())
    }

    /// Take a comment of `length` bytes.
    fn comment(&mut self, length: usize) {
        let start = self.position;
        let end = start + length;
        while self.position < end {
            self.comment_piece(TokenKind::Comment, end);
        }
        self.enclose(start);
    }

    /// Take a word of a comment, a mark in it or one other character, but
    /// nothing after `end`.
    fn comment_piece(&mut self, kind: TokenKind, end: usize) {
        let is_word = |character: char| !parts_words(character);
        let rest = &self.source[self.position..end];
        let word = &rest[..rest.find(|next| !is_word(next)).unwrap_or(rest.len())];
        let previous = self.previous();
        match word {
            "" if rest.starts_with("{{{") || rest.starts_with("}}}") => {
                self.take(TokenKind::RegionMarker, 3);
            }
            "" => self.take_char(kind),
            _ if previous.is_some_and(is_word) => self.take(kind, word.len()),
            "BEGIN" | "END" => self.take(TokenKind::RegionMarker, word.len()),
            "SPDX" if previous.is_none_or(parts_tags) => self.license_tag(kind, rest),
            "kate" if previous.is_none_or(parts_settings) => self.editor_settings(kind, rest),
            // Unlike the word in capitals, it needs its colon.
            "noqa" if rest.starts_with("noqa:") => self.take(TokenKind::Alert, "noqa:".len()),
            _ if ALERTS.contains(&word) => self.take(TokenKind::Alert, word.len()),
            _ => self.take(kind, word.len()),
        }
    }

    /// Take the tag of SPDX that `rest` may start with, and a license after it.
    fn license_tag(&mut self, kind: TokenKind, rest: &str) {
        let tag = LICENSE_TAGS.iter().find(|tag| {
            (rest.strip_prefix(**tag))
                .is_some_and(|after| after.is_empty() || after.starts_with(parts_tags))
        });
        let Some(tag) = tag else {
            return self.take(kind, "SPDX".len());
        };
        let mut length = tag.len();
        if *tag == "SPDX-License-Identifier:" {
            // A word that starts with a hyphen may end the comment.
            let mut may_start = true;
            for character in cut(&rest[length..]).chars() {
                let is_part = match character {
                    ' ' | '\t' | '(' | ')' => {
                        may_start = true;
                        true
                    }
                    '-' | '.' | '+' => !may_start,
                    _ => {
                        may_start = false;
                        character.is_ascii_alphanumeric()
                    }
                };
                if !is_part {
                    break;
                }
                length += character.len_utf8();
            }
        }
        self.take_marked("comments", kind, &rest[..length]);
    }

    /// Take the settings for the editor Kate that `rest` may start with.
    fn editor_settings(&mut self, kind: TokenKind, rest: &str) {
        if !rest.starts_with("kate:") {
            return self.take(kind, "kate".len());
        }
        let line = cut(rest).split('\n').next().unwrap_or_default();
        let line = ["*/", "-->", "*)"]
            .iter()
            .filter_map(|close| line.find(close))
            .min()
            .map_or(line, |end| &line[..end]);
        let length = line.rfind(';').map_or("kate:".len(), |end| end + 1);
        self.take_marked("comments", kind, &line[..length]);
    }

    /// Take text of a comment as the bundled definition of `language` marks it.
    fn take_marked(&mut self, language: &'static str, kind: TokenKind, text: &str) {
        let end = self.position + text.len();
        let tokens = self.comments.borrow_mut().tokens(language, text);
        for token in tokens {
            let kind = match token.kind {
                TokenKind::Comment => kind,
                marked => marked,
            };
            super::push_token(&mut self.tokens, kind, &token.text);
            self.position += token.text.len();
        }
        // The definition may have stopped early, but the text has to stay.
        self.take(kind, end - self.position);
    }
}

fn cut(text: &str) -> &str {
    const LIMIT: usize = 4096;
    let end = (0..=LIMIT.min(text.len()))
        .rev()
        .find(|end| text.is_char_boundary(*end))
        .unwrap_or(0);
    &text[..end]
}

/// Where `mark`, an ASCII character, comes first in `text`, if that is within
/// `limit` bytes. What comes later is not searched.
fn find_within(text: &str, mark: u8, limit: usize) -> Option<usize> {
    text.bytes().take(limit).position(|byte| byte == mark)
}

fn contains(words: &[&str], word: &str) -> bool {
    words.contains(&word)
}

#[cfg(test)]
mod tests {
    use super::super::MAX_LINE_BYTES;
    use super::super::tokenizer::CommentMarks;
    use super::{lex, tokenize};
    use crate::linear_time::assert_linear;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    const LANGUAGES: &[&str] = &[
        ".desktop",
        "ada",
        "awk",
        "bash",
        "c",
        "c#",
        "c++",
        "clojure",
        "cmake",
        "coldfusion",
        "common lisp",
        "css",
        "dart",
        "debiancontrol",
        "diff",
        "dockerfile",
        "elixir",
        "erlang",
        "fsharp",
        "go",
        "graphql",
        "groovy",
        "haskell",
        "html",
        "idl",
        "ini files",
        "java",
        "javascript",
        "jira",
        "json",
        "julia",
        "kotlin",
        "latex",
        "lua",
        "makefile",
        "matlab",
        "mediawiki",
        "monobasic",
        "nix",
        "objective caml",
        "objective-c",
        "octave",
        "opencl",
        "perl",
        "php",
        "postscript",
        "powershell",
        "protobuf",
        "python",
        "r script",
        "restructuredtext",
        "ruby",
        "rust",
        "scala",
        "scheme",
        "scilab",
        "sed",
        "sgml",
        "sql",
        "swift",
        "terraform",
        "toml",
        "typescript",
        "xml",
        "yaml",
        "zig",
    ];

    fn classes(language: &str, source: &str) -> String {
        let tokens = tokenize(language, source).unwrap();
        let text = tokens
            .iter()
            .map(|token| token.text.as_str())
            .collect::<String>();
        assert_eq!(text, source);
        tokens
            .iter()
            .map(|token| match token.kind.html_class() {
                Some(class) => format!("<{class} {}>", token.text),
                None => token.text.clone(),
            })
            .collect()
    }

    // Expected classes were observed with pinned Pandoc 3.14.
    #[test]
    fn token_classes_match_the_reference() {
        for (language, source, expected) in [
            (
                "python",
                "def f(a, b):  # TODO x",
                "<kw def> f(a, b):  <co # ><al TODO><co  x>",
            ),
            (
                "python",
                "x = f'{a!r} \\n' + r'\\d'",
                "x <op => <ss f'><sc {>a<sc !r}><ss  ><ch \\n><ss '> <op +> <vs r'><dv \\d><vs '>",
            ),
            (
                "bash",
                "count --all \"$x\" | wc -l",
                "<ex count> <at --all> <st \"><va $x><st \"> <kw |> <fu wc> <at -l>",
            ),
            (
                "bash",
                "case a in b) for c in d; do e[1]=2; done;; esac",
                "<cf case> a <kw in> <ss b><kw )> <cf for> c <kw in> d<kw ;> <cf do> <va e><op [><dv 1><op ]=>2<kw ;> <cf done;;> <cf esac>",
            ),
            (
                "haskell",
                "f :: Int -> [b]",
                "<ot f ::> <dt Int> <ot ->> [b]",
            ),
            (
                "json",
                "{\"a\": 1.5}",
                "<fu {><dt \"a\"><fu :> <fl 1.5><fu }>",
            ),
            (
                "c",
                r#"static char *s = "a%d\n"; x += 0x1Fu;"#,
                r#"<dt static> <dt char> <op *>s <op => <st "a><sc %d\n><st "><op ;> x <op +=> <bn 0x1F><bu u><op ;>"#,
            ),
            (
                "c++",
                r#"std::cout << value_ << 1.5f;"#,
                r#"<bu std::>cout <op <<> <va value_> <op <<> <fl 1.5><bu f><op ;>"#,
            ),
            (
                "css",
                r#".a:hover { color: #fff; margin: 0 auto }"#,
                r#"<fu .a><in :hover> { <kw color><ch :> <cn #fff><op ;> <kw margin><ch :> <dv 0> <bu auto> }"#,
            ),
            ("diff", r#"+added"#, r#"<va +added>"#),
            (
                "go",
                r#"x := []string{`a`}"#,
                r#"x <op :=> <op []><dt string><op {><st `a`><op }>"#,
            ),
            (
                "html",
                r#"<a href="b">c &amp; d</a>"#,
                r#"<dt <><kw a><ot  href><op =><st "b"><dt >>c <dv &amp;> d<dt </><kw a><dt >>"#,
            ),
            (
                "java",
                r#"@Override public String get() { return a.b; }"#,
                r#"<at @Override> <kw public> <bu String> <fu get><op ()> <op {> <cf return> a<op .><fu b><op ;> <op }>"#,
            ),
            (
                "javascript",
                r#"const f = (x) => `a${x}` / 2;"#,
                r#"<kw const> f <op => (x) <kw =>> <vs `a><sc ${>x<sc }><vs `> <op /> <dv 2><op ;>"#,
            ),
            (
                "latex",
                r#"\section{A} $x^\alpha$ % c"#,
                r#"<kw \section>{A} <ss $x^><sc \alpha><ss $> <co % c>"#,
            ),
            (
                "lua",
                r#"local t = {x = #s .. 'a'}"#,
                r#"<kw local> <va t> <op => <op {><va x> <op => <op #><va s> <op ..> <st 'a'><op }>"#,
            ),
            (
                "lua",
                "local type, a <x> = b.type, c:read()\nd {e} -= 1x",
                "<kw local> <va type><op ,> <va a> <er <x>> <op => <va b><op .><va type><op ,> <va c><op :><fu read><op ()>\nd <op {><va e><op }> <er -=> <dv 1><er x>",
            ),
            (
                "lua",
                "\"a\\\nb\n}, function f() until end end",
                "<st \"a><sc \\>\n<st b>\n<er },> <kw function> f<op ()> <cf until> <kw end> <cf end>",
            ),
            (
                "makefile",
                r#"all: $(OBJ) b"#,
                r#"<dv all:><dt  ><ch $(><dt OBJ><ch )><dt  b>"#,
            ),
            (
                "perl",
                r#"my $x = "a $y\n";"#,
                r#"<kw my> <dt $x> <op => <ot "><st a ><dt $y><ch \n><ot ">;"#,
            ),
            (
                "php",
                r#"$a->b('c', FOO);"#,
                r#"<va $a>->b(<st 'c'><ot ,> <cn FOO>)<ot ;>"#,
            ),
            (
                "php",
                r#"<?php #[A(1)] f(...$b, 1., 09, "${a} $b[k]"); ?> <?php"#,
                r#"<kw <?php> <at #[><cn A>(<dv 1>)<at ]> f(...<va $b><ot ,> <fl 1.><ot ,> <er 09><ot ,> <st "><va $>{<va a>}<st  ><va $b>[<st k>]<st ">)<ot ;> <kw ?>> <op <><ot ?>php"#,
            ),
            (
                "cmake",
                r##"set(a "b ${c}" ON) # d"##,
                r##"<kw set>(a <st "b ><dv ${c}><st "> <ot ON>) <co # d>"##,
            ),
            (
                "r script",
                r#"x <- c(1, b = TRUE)"#,
                r#"x <ot <-> <fu c>(<dv 1>, <at b => <cn TRUE>)"#,
            ),
            (
                "ruby",
                r#"puts "a#{b}", :c"#,
                r#"<fu puts> <st "a><sc #{>b<sc }><st ">, <wa :c>"#,
            ),
            (
                "rust",
                r#"let v: Vec<u8> = vec![1];"#,
                r#"<kw let> v<op :> <dt Vec><op <><dt u8><op >> <op => <pp vec!>[<dv 1>]<op ;>"#,
            ),
            (
                "sql",
                r#"SELECT COUNT(*) FROM t WHERE a = 'b''c'"#,
                r#"<kw SELECT> <fu COUNT>(<op *>) <kw FROM> t <kw WHERE> a <op => <st 'b><ch ''><st c'>"#,
            ),
            (
                "toml",
                r#"a.b = [1, 2.5, true]"#,
                r#"<dt a.b> <op => <op [><dv 1><op ,> <fl 2.5><op ,> <cn true><op ]>"#,
            ),
            (
                "typescript",
                r#"let x: string | null = y as any;"#,
                r#"<kw let> x<op :> <dt string> <op |> <dt null> <op => y <im as> <dt any><op ;>"#,
            ),
            (
                "xml",
                r#"<a b="c">&lt;</a>"#,
                r#"<<kw a> <ot b=><st "c">><dv &lt;></<kw a>>"#,
            ),
            (
                "yaml",
                r#"- a: [1, b] # c"#,
                r#"<kw - ><fu a><kw :><at  ><kw [><dv 1><kw ,><at  b><kw ]><at  ><co # c>"#,
            ),
            (
                ".desktop",
                r##"Name[de]=Tide # x"##,
                r##"<dt Name><dv [de]>=Tide # x"##,
            ),
            (
                "ada",
                r##"pragma Pack (T); X := 16#F.8#E2 + 1.5; end if; -- (TODO) SPDX-License-Identifier: MIT"##,
                r##"<kw pragma> <ex Pack> <op (>T<op )>; X <op :=> <bn 16#><fl F.8><bn #><dv E2> <op +> <fl 1.5>; <kw end if>; <co -- (><al TODO><co ) ><an SPDX-License-Identifier: MIT>"##,
            ),
            (
                "debiancontrol",
                r##"Depends: a (>= 1) | b [arm64], ${x:Y}"##,
                r##"<kw Depends:><dt  a ><kw (>=><dv  1><kw )><dt  ><kw |><dt  b ><kw [><dv arm64><kw ],><dt  ><kw ${><va x:Y><kw }>"##,
            ),
            (
                "idl",
                r##"oneway void f(in any x, out octet y); // BEGIN"##,
                r##"<kw oneway> <dt void> f<op (><kw in> <kw any> x<op ,> <kw out> <dt octet> y<op )>; <co // ><re BEGIN>"##,
            ),
            (
                "opencl",
                r##"kernel int2 f(__global half *a) { return 1.5f + 0x1F; }"##,
                r##"<kw kernel> <dt int2> f<op (><kw __global> <dt half> <op *>a<op )> <op {> <kw return> <fl 1.5f> <op +> <bn 0x1F><op ;> <op }>"##,
            ),
            (
                "postscript",
                r##"/a { 72 mul (b) show } def % c"##,
                r##"<dt /a> { <dv 72> <kw mul> <st (b)> <kw show> } <kw def> <co % c>"##,
            ),
            (
                "scilab",
                r##"y = sin(1.5e2) // c"##,
                r##"y = <fu sin>(<fl 1.5e2>) <co // c>"##,
            ),
            (
                "coldfusion",
                r##"<cfset a = "b"> <cfscript>x = Now();</cfscript> &amp;"##,
                r##"<fu <cfset><ot  a><fu  >=<fu  ><st "b"><fu >> <wa <cfscript>>x <kw => <fu Now><kw ()>;<wa </cfscript>> <in &amp;>"##,
            ),
            ("java", r##"a . b"##, r##"a <op .> <fu b>"##),
            (
                "jira",
                r##"a *bold* [text|http://b.c] {{mono}} {code:python}pass{code}"##,
                r##"a <dv *>bold<dv *> <dv [><an text><dv |><pp http://b.c><dv ]> <dv {{>mono<dv }}> <dv {code:><ot python><dv }><cf pass><dv {code}>"##,
            ),
            (
                "mediawiki",
                r##"'''a''' [[b|c]] {{d|e=f}} <br />"##,
                r##"<dv '''>a<dv '''> <dv [[>b<dv |>c<dv ]]> <dv {{><ot d><dv |>e<dv =>f<dv }}> <kw <br >/>"##,
            ),
            (
                "restructuredtext",
                r##".. note:: a_ and :ref:`b`, ``c`` or `d`_"##,
                r##"<dt .. note:: ><ot a_> and <kw :ref:><dv `b`>, <dt ``c``> or <ot `d`_>"##,
            ),
            (
                "sgml",
                r##"<a b="c" d>e</a>"##,
                r##"<kw <a><ot  b>=<dt "c"><ot  d><kw >>e<kw </a>>"##,
            ),
        ] {
            assert_eq!(classes(language, source), expected);
        }
    }

    #[test]
    fn unfinished_code_keeps_every_byte() {
        for language in LANGUAGES {
            for source in [
                "16#F.é",
                "{code:é",
                "{code}é{code",
                "{panel:a=",
                "[[é",
                "{{a|b=",
                "{|\n|é=\"",
                "{|\n\n",
                ".. é\n   \n   é",
                "é::\n\n  é\n é",
                ".. code::",
                ":é:`é",
                "<cfscript>é",
                "<style>{é:",
                "kate:é; SPDX-License-Identifier: é",
                "-- kate: a",
                "",
                "'",
                "\"",
                "'''",
                "f'{",
                "f'{f'{",
                "$(",
                "${",
                "`",
                "<<",
                "<<E",
                "<<\"A",
                "<<'A",
                "<<\"A€",
                "x = <<~'A\nb\nA\n",
                "<<<A\n\\u\n}é\n",
                ":nth-child(*) a{}",
                ":nth-child(:b(é",
                "{-",
                "\\",
                "é\u{0}\"é",
                "$((",
                "r'[",
                "\"\\",
                "case x in",
                "0x",
                "1e",
                "@",
                "'\\",
                "--",
                "{-#",
                "`a",
                "%(",
                "${a[",
                "[[",
                "((",
                "for ((",
                "/*",
                "/**",
                "/** @param {",
                "//",
                "/a[",
                "`${",
                "R\"x(",
                "#",
                "#if 0",
                "#define X \\",
                "'\\''",
                "b'",
                "r#\"",
                "[[",
                "[",
                "{",
                "a: \"x",
                "- - ? ",
                "a = [",
                "<",
                "</",
                "<!",
                "<!DOCTYPE a [",
                "<a b=",
                "<a b=\"é",
                "<script>",
                "<?",
                "&",
                "&a",
                "%w[",
                "<<A\né",
                "<<<A",
                "\"#{",
                "\"{$",
                "$",
                "$(",
                "$(call a,",
                "\tx \\",
                "define",
                "a::b:",
                "q(",
                "s{a}",
                "m/é[",
                "@{",
                "%",
                "\\begin{",
                "\\begin{align}\\text{",
                "\\begin{minted}{c}",
                "\\verb|",
                "$\\",
                "a{b:",
                "a{b:url(",
                ":nth-child(é",
                "[a=",
                "@media (",
                "--[[",
                "\\u",
                "\\x",
                "1.é",
                "0é",
                "1e+",
                "?é",
                "é",
            ] {
                classes(language, source);
            }
            classes(language, &"$(".repeat(5000));
            classes(language, &"\"$(".repeat(5000));
            classes(language, &"f'{".repeat(5000));
            classes(language, &"{-".repeat(5000));
        }
    }

    const LIMIT: Duration = Duration::from_secs(10);

    /// Text that lexers may scan again at every place, on one line each. A lexer
    /// that does so takes minutes for it.
    const REPEATED: &[&str] = &[
        "/[", "'", "\"", "<", "<<A ", "$(", "$ {", "[", "@{", " ", "a:", "`${", "|", "&", "$ENV{",
        "é", "a-", "1.", "$$", "{", "\"\"", ";", "#", "\\", "(*",
    ];

    const UNCLOSED_MARKS: &[(&str, &str)] = &[
        ("bash", "(}"),
        ("bash", "<(}"),
        ("dockerfile", "RUN (}"),
        // Spaces, because a search for one character passes over text fast.
        (
            "php",
            "\"$a[                                                            ",
        ),
        ("ada", "16#"),
        ("ada", "-- kate: a "),
        ("ada", "-- SPDX-License-Identifier: MIT "),
        ("jira", "{code:a"),
        ("jira", "{color:a"),
        ("jira", "{panel:a"),
        ("mediawiki", "<nowiki a"),
        ("restructuredtext", ":a:`b "),
        ("restructuredtext", ".. a\n\n"),
        ("restructuredtext", "a::\n\n"),
    ];

    /// The same for the marks of some languages and of comments.
    const REPEATED_MARKS: &[(&str, &[&str])] = &[
        (
            "ada",
            &[
                "16#",
                "-- SPDX-License-Identifier: MIT ",
                "-- kate: a; ",
                "-- {{{",
            ],
        ),
        (
            "coldfusion",
            &["<a b=", "<cfset a", "<style>a{b:", "<script>a("],
        ),
        (
            "jira",
            &["*b", "_b", "{{", "{code}", "{code:a", "[a", "!a", "|a"],
        ),
        (
            "mediawiki",
            &[
                "[[",
                "{{",
                "{{{",
                "''",
                "<a b=",
                "[http://a ",
                "{|\n|a=",
                "== ",
            ],
        ),
        (
            "restructuredtext",
            &[
                "`a ",
                "``a",
                "|a",
                ".. ",
                ":a:`",
                "a::\n b\n",
                "*a",
                "http://a>",
            ],
        ),
        ("sgml", &["<a b=", "<!--", "<a "]),
    ];

    #[test]
    fn repeated_marks_take_linear_time() {
        for (language, units) in REPEATED_MARKS {
            for unit in *units {
                assert_linear(&format!("{language}: {unit:?}"), 20_000, LIMIT, |size| {
                    classes(language, &unit.repeat(size));
                });
            }
        }
    }

    /// Marks that never end, at a size at which looking for the end in the whole
    /// line each time takes far longer than the limit.
    #[test]
    fn unclosed_marks_on_long_lines_take_linear_time() {
        for (language, unit) in UNCLOSED_MARKS {
            let name = format!("{language}: {unit:?}");
            assert_linear(&name, 100_000, Duration::from_secs(1), |size| {
                classes(language, &unit.repeat(size));
            });
        }
    }

    /// Marks after an opening one, whose ends are looked for in vain.
    const MARKS_WITHIN: &[(&str, &str, &str)] = &[
        ("c++", "", "R\""),
        ("cmake", "set(", "a-"),
        ("css", "", ":a("),
        ("css", "", "a:nth-child(:b("),
        ("java", "/** ", "&a"),
        ("java", "/** ", "{@code "),
        ("javascript", "/** ", "@a"),
        ("latex", "", "\\begin{"),
        ("lua", "", "function "),
        ("lua", "", "if end "),
        ("lua", "", "a."),
        ("lua", "", "--["),
        ("lua", "", "[="),
        ("lua", "", "'\n"),
        ("lua", "'\n", "[-"),
        ("lua", "a", " "),
        ("lua", "local ", "a, "),
        ("lua", "local a", "<"),
        ("lua", "\"", "\\u"),
        ("lua", "\"", "\\z\n"),
        ("makefile", "", "else "),
        ("perl", "\"", "${"),
        ("php", "<?php \"", "\\u"),
        ("php", "", "$"),
        ("php", "\"", "${a"),
        ("php", "\"", "$a["),
        ("php", "#[", "["),
        ("php page", "", "<?"),
        ("php page", "", "a"),
        ("php source", "if (", "("),
        ("python", "\"", "%("),
        ("python", "\"", "\\N{"),
        ("ruby", "<<A\n", "#{"),
        ("rust", "\"", "\\u{"),
    ];

    #[test]
    fn marks_within_others_take_linear_time_and_no_deep_stack() {
        for (language, open, unit) in MARKS_WITHIN {
            let name = format!("{language}: {open:?} and {unit:?}");
            assert_linear(&name, 100_000, Duration::from_secs(1), |size| {
                classes(language, &format!("{open}{}", unit.repeat(size)));
            });
        }
    }

    /// The languages are shared out between tests, which run side by side.
    fn check_long_lines(part: usize) {
        for language in LANGUAGES.iter().skip(part).step_by(PARTS) {
            for unit in REPEATED {
                assert_linear(&format!("{language}: {unit:?}"), 20_000, LIMIT, |size| {
                    classes(language, &unit.repeat(size));
                });
            }
        }
        if part == 0 {
            for unit in REPEATED {
                assert_linear(
                    &format!("dockerfile: RUN {unit:?}"),
                    20_000,
                    LIMIT,
                    |size| {
                        classes("dockerfile", &format!("RUN {}", unit.repeat(size)));
                    },
                );
            }
        }
    }

    const PARTS: usize = 8;

    macro_rules! long_line_tests {
        ($($name:ident: $part:expr),* $(,)?) => {
            $(#[test]
            fn $name() {
                check_long_lines($part);
            })*
        };
    }

    long_line_tests! {
        long_lines_take_linear_time_0: 0,
        long_lines_take_linear_time_1: 1,
        long_lines_take_linear_time_2: 2,
        long_lines_take_linear_time_3: 3,
        long_lines_take_linear_time_4: 4,
        long_lines_take_linear_time_5: 5,
        long_lines_take_linear_time_6: 6,
        long_lines_take_linear_time_7: 7,
    }

    /// Comments of Lua whose words never end, or that have many rules to try.
    const LONG_LUA_COMMENTS: &[(&str, &str)] = &[
        ("--- @param ", "-"),
        ("--- @param ", "a"),
        ("--- @param ", "é"),
        ("--- @param ", ".-"),
        ("--- ", "@param -"),
        ("--- ", "@see <"),
        ("--- ", "<a"),
        ("--- ", "&a"),
        ("--! @defgroup ", "+"),
        ("--- @return ", "<!"),
    ];

    #[test]
    fn many_documentation_comments_take_linear_time_and_keep_their_text() {
        const LENGTH: usize = 3_000;
        const { assert!(LENGTH < MAX_LINE_BYTES) };
        for (open, unit) in LONG_LUA_COMMENTS {
            let line = format!("{open}{}\n", unit.repeat(LENGTH / unit.len()));
            for (language, before, after) in [
                ("lua", "", ""),
                ("markdown", "```lua\n", "```\n"),
                ("latex", "\\begin{luacode}\n", "\\end{luacode}\n"),
                ("context", "\\startluacode\n", "\\stopluacode\n"),
            ] {
                let name = format!("{language}: {open:?} and {unit:?}");
                assert_linear(&name, 64, Duration::from_secs(2), |size| {
                    let source = format!("{before}{}{after}", line.repeat(size));
                    let tokens = super::super::tokenize(language, &source).unwrap().unwrap();
                    let text: String = tokens.into_iter().map(|token| token.text).collect();
                    assert!(text == source, "{name}");
                });
            }
        }
    }

    #[test]
    fn comments_share_their_steps_and_stay_whole_without_them() {
        let line = "--- @param tide b\n";
        let marks = Rc::new(RefCell::new(CommentMarks::new(0)));
        let mut last = Vec::new();
        for _ in 0..200 {
            let source = line.repeat(100);
            let (tokens, _) = lex("lua", &source, super::Before::default(), marks.clone()).unwrap();
            let text: String = tokens.iter().map(|token| token.text.as_str()).collect();
            assert_eq!(text, source);
            last = tokens;
        }
        let is_plain =
            |token: &super::Token| token.kind == super::TokenKind::Comment || token.text == "\n";
        assert!(last.iter().all(is_plain));
    }

    #[test]
    fn long_documentation_takes_linear_time() {
        for language in ["c", "dart", "java", "javascript", "lua", "php"] {
            for unit in [
                "@code ",
                "@code\n/// ",
                "@param ",
                "@typedef <",
                "<a b=",
                "{@code ",
                "{@link ",
                " * ",
                "é.\t",
                "&a",
                "\\",
            ] {
                for open in ["/** ", "/// ", "--- "] {
                    let name = format!("{language}: {open}{unit:?}");
                    // A longer line would be refused before any rule is tried.
                    let line = |length: usize| {
                        let units = length.min(MAX_LINE_BYTES / 2) / unit.len();
                        format!("{open}{}\n", unit.repeat(units))
                    };
                    assert!(line(usize::MAX).len() < MAX_LINE_BYTES);
                    assert_linear(&name, MAX_LINE_BYTES / 2, LIMIT, |size| {
                        classes(language, &line(size));
                    });
                    assert_linear(&format!("{name}, many lines"), 40, LIMIT, |size| {
                        classes(language, &line(2_000).repeat(size));
                    });
                    classes(language, &format!("{open}{unit}*/ {unit}"));
                }
            }
        }
    }
}
