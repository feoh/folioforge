//! Documentation comments in the manner of Doxygen and JSDoc, which many
//! languages share: tags after `@` or `\`, HTML and entities.
use super::{Lexer, TokenKind, contains, is_word_character};

/// Tags whose next word stands out.
const NAMING: &[&str] = &[
    "a",
    "addtogroup",
    "anchor",
    "b",
    "c",
    "category",
    "cite",
    "class",
    "cond",
    "copybrief",
    "copydetails",
    "copydoc",
    "def",
    "defgroup",
    "dir",
    "dontinclude",
    "e",
    "elseif",
    "em",
    "enum",
    "example",
    "exception",
    "extends",
    "file",
    "headerfile",
    "htmlinclude",
    "if",
    "ifnot",
    "implements",
    "include",
    "includelineno",
    "interface",
    "link",
    "memberof",
    "mscfile",
    "namespace",
    "p",
    "package",
    "page",
    "paragraph",
    "param",
    "param[in,out]",
    "param[in]",
    "param[out]",
    "property",
    "ref",
    "related",
    "relatedalso",
    "relates",
    "relatesalso",
    "retval",
    "section",
    "snippet",
    "struct",
    "subpage",
    "subsection",
    "subsubsection",
    "throw",
    "throws",
    "tparam",
    "union",
    "verbinclude",
    "version",
    "weakgroup",
    "xrefitem",
];
/// Tags after which the whole line stands out.
const TITLING: &[&str] = &[
    "addindex",
    "copyright",
    "fn",
    "ingroup",
    "line",
    "mainpage",
    "name",
    "overload",
    "par",
    "skip",
    "skipline",
    "typedef",
    "until",
    "var",
    "vhdlflow",
];
/// Tags that stand alone.
const PLAIN: &[&str] = &[
    "arg",
    "attention",
    "author",
    "authors",
    "brief",
    "bug",
    "callergraph",
    "callgraph",
    "date",
    "deprecated",
    "details",
    "else",
    "endcond",
    "endhtmlonly",
    "endif",
    "endinternal",
    "endlatexonly",
    "endlink",
    "endmanonly",
    "endrtfonly",
    "endxmlonly",
    "hideinitializer",
    "htmlonly",
    "internal",
    "invariant",
    "latexonly",
    "li",
    "manonly",
    "n",
    "nosubgrouping",
    "post",
    "pre",
    "protected",
    "protectedsection",
    "public",
    "publicsection",
    "remark",
    "remarks",
    "result",
    "return",
    "returns",
    "rtfonly",
    "sa",
    "see",
    "short",
    "showinitializer",
    "since",
    "static",
    "tableofcontents",
    "test",
    "todo",
    "xmlonly",
];
/// Tags that start text which only the same tag with `end` before it ends.
const VERBATIM: &[&str] = &["code", "dot", "msc", "verbatim"];
/// Characters that end a name.
const DELIMITERS: &[char] = &['[', ']', ',', '?', ';', '(', ')'];

/// The length of a comment at the start of the text that has only the mark `@{` or
/// `@}` of a group.
fn region_length(text: &str) -> usize {
    let blanks = |text: &str| text.len() - text.trim_start_matches([' ', '\t']).len();
    let Some(rest) = text.strip_prefix("//").or_else(|| text.strip_prefix("/*")) else {
        return 0;
    };
    let rest = &rest[blanks(rest)..];
    let Some(rest) = rest.strip_prefix("@{").or_else(|| rest.strip_prefix("@}")) else {
        return 0;
    };
    let rest = &rest[blanks(rest)..];
    let end = match rest.strip_prefix("*/") {
        Some(rest) if text.starts_with("/*") => rest,
        None if text.starts_with("//") && (rest.is_empty() || rest.starts_with('\n')) => rest,
        _ => return 0,
    };
    text.len() - end.len()
}

/// The length of the documentation comment at the start of the text.
pub(super) fn block_length(text: &str) -> usize {
    let is_starred =
        text.starts_with("/**") && !text.starts_with("/**/") && !text.starts_with("/***");
    if !is_starred && !text.starts_with("/*!") {
        return region_length(text);
    }
    text[3..]
        .find("*/")
        .map_or(text.len(), |index| index + "/***/".len())
}

/// The length of the documentation in a line comment at the start of the text.
pub(super) fn line_length(text: &str) -> usize {
    if !(text.starts_with("///") || text.starts_with("//!")) || text.starts_with("////") {
        let length = region_length(text);
        return if text.starts_with("//") { length } else { 0 };
    }
    text.find('\n').unwrap_or(text.len())
}

/// The length of the documentation in line comments that follow each other.
pub(super) fn lines_length(text: &str) -> usize {
    let mut end = line_length(text);
    while end > 0 {
        let rest = &text[end..];
        let indent = rest.len() - rest.trim_start().len();
        match line_length(&rest[indent..]) {
            0 => return end,
            length => end += indent + length,
        }
    }
    0
}

/// Take all the text of a lexer that has just such comments.
pub(super) fn lines(lexer: &mut Lexer<'_>) {
    if by_definition(lexer, lexer.rest().len()) {
        return;
    }
    while !lexer.rest().is_empty() {
        lexer.take_span(TokenKind::Normal, char::is_whitespace);
        documentation(lexer, lexer.line_length());
    }
}

/// Take all the text of a lexer that has just one documentation comment.
pub(super) fn whole(lexer: &mut Lexer<'_>) {
    documentation(lexer, lexer.rest().len());
}

/// Take documentation comments of `length` bytes by the bundled definition. It may
/// reach a limit, and then nothing is taken.
pub(super) fn by_definition(lexer: &mut Lexer<'_>, length: usize) -> bool {
    let text = &lexer.rest()[..length];
    let tokens = lexer.comments.borrow_mut().tokens("doxygen", text);
    if tokens.iter().map(|token| token.text.len()).sum::<usize>() < length {
        return false;
    }
    let start = lexer.position;
    for token in tokens {
        super::super::push_token(&mut lexer.tokens, token.kind, &token.text);
    }
    lexer.position += length;
    lexer.enclose(start);
    true
}

/// Take a documentation comment of `length` bytes.
pub(super) fn documentation(lexer: &mut Lexer<'_>, length: usize) {
    if by_definition(lexer, length) {
        return;
    }
    let start = lexer.position;
    if region_length(lexer.rest()) == length {
        lexer.take(TokenKind::RegionMarker, length);
        return lexer.enclose(start);
    }
    let end = start + length;
    let comment = &lexer.rest()[..length];
    let is_block = comment.starts_with("/*");
    let mark = if is_block && comment.len() > 4 && comment.ends_with("*/") {
        2
    } else {
        0
    };
    let mut comment = Documentation {
        lexer,
        end: end - mark,
        is_block,
    };
    let is_open = comment.text();
    let kind = if is_open {
        TokenKind::Error
    } else {
        TokenKind::Comment
    };
    lexer.take(kind, mark);
    lexer.enclose(start);
}

struct Documentation<'l, 's> {
    lexer: &'l mut Lexer<'s>,
    /// Where the text ends, before the mark that closes the comment.
    end: usize,
    is_block: bool,
}

impl<'s> Documentation<'_, 's> {
    fn rest(&self) -> &'s str {
        &self.lexer.source[self.lexer.position..self.end]
    }

    fn take(&mut self, kind: TokenKind, length: usize) {
        self.lexer.take(kind, length);
    }

    fn take_blanks(&mut self) {
        let rest = self.rest();
        let length = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        self.take(TokenKind::Comment, length);
    }

    /// Returns whether verbatim text is still open at the end.
    fn text(&mut self) -> bool {
        while self.lexer.position < self.end {
            let rest = self.rest();
            let start = rest.find(['@', '\\', '<', '&']).unwrap_or(rest.len());
            self.lexer.comment(start);
            let rest = &rest[start..];
            if rest.is_empty() {
                break;
            } else if rest.starts_with('<') {
                self.html();
            } else if rest.starts_with('&') {
                let length = entity(rest);
                let kind = if length > 1 {
                    TokenKind::Other
                } else {
                    TokenKind::Comment
                };
                self.take(kind, length);
            } else if self.tag() {
                return true;
            }
        }
        false
    }

    /// Take a tag and what belongs to it. Returns whether it starts verbatim
    /// text that does not end.
    fn tag(&mut self) -> bool {
        let rest = self.rest();
        let Some(first) = rest[1..]
            .chars()
            .next()
            .filter(|next| !next.is_whitespace())
        else {
            self.take(TokenKind::Comment, 1);
            return false;
        };
        if matches!(
            first,
            '"' | '#' | '$' | '%' | '&' | '.' | '<' | '=' | '>' | '@' | '\\' | '|'
        ) {
            self.take(TokenKind::SpecialChar, 2);
            return false;
        }
        if rest.starts_with('@') && matches!(first, '{' | '}') {
            self.take(TokenKind::RegionMarker, 2);
            return false;
        }
        let word = rest[1..]
            .find(|character| !is_word_character(character))
            .unwrap_or(rest.len() - 1);
        let directed = ["param[in,out]", "param[in]", "param[out]"]
            .into_iter()
            .find(|name| rest[1..].starts_with(name));
        let name = directed.unwrap_or(&rest[1..=word]);
        let is_verbatim = contains(VERBATIM, name);
        let is_stray_end = name
            .strip_prefix("end")
            .is_some_and(|name| contains(VERBATIM, name));
        // A full stop in the middle belongs to the tag.
        let goes_on = rest[1 + name.len()..]
            .strip_prefix('.')
            .is_some_and(|rest| rest.starts_with(|next: char| !next.is_whitespace()));
        let follows_tab = self.lexer.previous() == Some('\t');
        let is_known = !goes_on
            && (is_verbatim
                || is_stray_end
                || matches!(name, "image" | "note" | "warning")
                || [NAMING, TITLING, PLAIN]
                    .iter()
                    .any(|list| contains(list, name)));
        let kind = match name {
            "note" => TokenKind::Information,
            "warning" => TokenKind::Warning,
            _ if is_stray_end => TokenKind::Error,
            _ => TokenKind::Annotation,
        };
        let length = if is_known {
            1 + name.len()
        } else {
            rest.find(char::is_whitespace).unwrap_or(rest.len())
        };
        self.take(kind, length);
        if !is_known || follows_tab || self.rest().starts_with(['@', '\\']) {
            return false;
        }
        if is_verbatim {
            return self.verbatim(name);
        } else if contains(NAMING, name) {
            self.name();
        } else if name == "image" {
            self.name();
            self.name();
        } else if contains(TITLING, name) {
            self.title();
        }
        false
    }

    /// Take text up to its end tag, which can be in a line comment further on.
    fn verbatim(&mut self, name: &str) -> bool {
        loop {
            let rest = self.rest();
            let end = rest.match_indices(['@', '\\']).find(|(index, _)| {
                rest[index + 1..]
                    .strip_prefix("end")
                    .and_then(|rest| rest.strip_prefix(name))
                    .is_some_and(|rest| !rest.starts_with(is_word_character))
            });
            let start = end.map_or(rest.len(), |(index, _)| index);
            self.take(TokenKind::Comment, start);
            if start < rest.len() {
                self.take(TokenKind::Annotation, "@end".len() + name.len());
                return false;
            }
            if self.is_block {
                return true;
            }
            let next = self.lexer.rest();
            let indent = next.len() - next.trim_start().len();
            if !["///", "//!"]
                .iter()
                .any(|open| next[indent..].starts_with(open))
            {
                return false;
            }
            self.take(TokenKind::Normal, indent);
            self.end = self.lexer.position + self.lexer.line_length();
        }
    }

    /// Take the next word on the line.
    fn name(&mut self) {
        let rest = self.rest();
        let skipped = rest
            .find(|character| !matches!(character, ' ' | '\t') && !DELIMITERS.contains(&character))
            .unwrap_or(rest.len());
        self.take(TokenKind::Comment, skipped);
        let rest = &rest[skipped..];
        let length = rest
            .char_indices()
            .find(|(index, character)| {
                let ends_sentence = *character == '.'
                    && *index > 0
                    && !rest[index + 1..].starts_with(|next: char| !next.is_whitespace());
                character.is_whitespace() || DELIMITERS.contains(character) || ends_sentence
            })
            .map_or(rest.len(), |(index, _)| index);
        self.take(TokenKind::CommentVariable, length);
    }

    fn title(&mut self) {
        loop {
            self.take_blanks();
            let rest = self.rest();
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                return;
            }
            if rest.starts_with('<') {
                self.html();
            } else {
                let first = rest.chars().next().map_or(0, char::len_utf8);
                let length = first
                    + rest[first..]
                        .find(|character: char| character.is_whitespace() || character == '<')
                        .unwrap_or(rest.len() - first);
                self.take(TokenKind::Documentation, length);
            }
        }
    }

    /// Take an HTML tag, or the character if none starts here.
    fn html(&mut self) {
        let rest = self.rest();
        let open = 1 + usize::from(rest[1..].starts_with('/'));
        let name = rest[open..]
            .find(|character: char| {
                !(is_word_character(character) || matches!(character, '-' | '.' | ':' | '@'))
            })
            .unwrap_or(rest.len() - open);
        if name == 0 {
            self.take(TokenKind::Comment, 1);
            return;
        }
        self.take(TokenKind::Keyword, open + name);
        loop {
            let rest = self.rest();
            let mark = rest.find(['>', '=']).unwrap_or(rest.len());
            let slash = usize::from(rest[mark..].starts_with('>') && rest[..mark].ends_with('/'));
            self.take(TokenKind::Other, mark - slash);
            let rest = self.rest();
            if !rest.starts_with('=') {
                self.take(TokenKind::Keyword, (slash + 1).min(rest.len()));
                return;
            }
            // Only a quoted value ends here.
            let quote = rest.find(['"', '\'']).unwrap_or(rest.len());
            self.take(TokenKind::Other, quote);
            let rest = self.rest();
            let length = rest.chars().next().map_or(0, |quote| {
                rest[1..].find(quote).map_or(rest.len(), |index| index + 2)
            });
            self.take(TokenKind::Type, length);
        }
    }
}

/// The length of the named entity at the start of the text, or one.
fn entity(text: &str) -> usize {
    let name = text[1..]
        .find(|character: char| !character.is_ascii_alphabetic())
        .unwrap_or(text.len() - 1);
    if name > 0 && text[1 + name..].starts_with(';') {
        name + 2
    } else {
        1
    }
}
