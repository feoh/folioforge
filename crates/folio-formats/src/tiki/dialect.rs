//! TikiWiki block and inline rules.
//!
//! The reference reader is a Parsec grammar, and its observable recovery
//! depends on Parsec's backtracking rules: an alternative is only tried when
//! the previous one failed without consuming input, `try` rewinds, and a
//! partially matched literal (`string`) counts as consumed. Every rule here
//! returns `Err(())` on failure and leaves `pos` where it stopped, so
//! "consumed" means `pos` moved; `attempt` is Parsec's `try`.
use super::builder::Inlines;
use super::identifiers::{IdentifierOptions, IdentifierRegistry, haskell_is_space};
use crate::common::closing::MarkPlaces;
use crate::common::entities::reference_end;
use crate::dokuwiki::entities::named_character_reference;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use std::collections::HashMap;

type PResult<T> = Result<T, ()>;

/// Inline constructs may nest (and, while backtracking, attempt to nest)
/// at most this deep; deeper input is rejected instead of exhausting the
/// stack. Each level costs about 1.5 KiB in unoptimized builds, so this fits
/// a 2 MiB thread stack.
pub(super) const MAX_INLINE_DEPTH: usize = 400;

#[derive(Debug)]
pub(super) enum ParseFailure {
    /// The grammar rejected the input (Pandoc reports a parse error).
    Syntax {
        line: usize,
        column: usize,
    },
    /// `~NNN~` names a value Pandoc's `chr` rejects; Pandoc aborts.
    InvalidCharacterEscape(i64),
    TooDeep,
}

#[derive(Clone, Copy)]
struct Mark {
    pos: usize,
    allow_links: bool,
}

/// End delimiters threaded through `between`.
#[derive(Clone, Copy)]
enum End {
    /// `try (string sep <* endMarker)`, used by `enclosed`.
    Enclosed(&'static str),
    /// A bare `string`, which consumes on a partial match.
    Literal(&'static str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ListType {
    None,
    Numbered,
    Bullet,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ListNesting {
    kind: ListType,
    depth: usize,
}

type InlineMemo = HashMap<(usize, bool), Option<(Inlines, usize)>>;

pub(super) struct Parser {
    input: Vec<char>,
    pos: usize,
    allow_links: bool,
    identifiers: IdentifierRegistry,
    identifier_options: IdentifierOptions,
    /// Packrat memo for `inline`, whose result depends only on the input,
    /// position and link permission; without it unclosed openers backtrack
    /// exponentially.
    memo: InlineMemo,
    /// Where links can end in the input that is being read.
    marks: MarkPlaces,
    depth: usize,
    /// Inside `lookAhead`/`notFollowedBy`, whose state changes Parsec
    /// discards; headings parsed there must not claim identifiers.
    speculative: usize,
    fatal: Option<ParseFailure>,
}

pub(super) fn parse(
    source: &str,
    identifier_options: IdentifierOptions,
) -> Result<Vec<Block>, ParseFailure> {
    let mut parser = Parser {
        input: source.chars().collect(),
        pos: 0,
        allow_links: true,
        identifiers: IdentifierRegistry::default(),
        identifier_options,
        memo: HashMap::new(),
        marks: MarkPlaces::default(),
        depth: 0,
        speculative: 0,
        fatal: None,
    };
    let result = parser.document();
    if let Some(failure) = parser.fatal.take() {
        return Err(failure);
    }
    result.map_err(|()| {
        let consumed = &parser.input[..parser.pos.min(parser.input.len())];
        let line = consumed.iter().filter(|ch| **ch == '\n').count() + 1;
        let column = consumed.iter().rev().take_while(|ch| **ch != '\n').count() + 1;
        ParseFailure::Syntax { line, column }
    })
}

impl Parser {
    // ---- Parsec primitives -------------------------------------------------

    fn mark(&self) -> Mark {
        Mark {
            pos: self.pos,
            allow_links: self.allow_links,
        }
    }

    fn reset(&mut self, mark: Mark) {
        self.pos = mark.pos;
        self.allow_links = mark.allow_links;
    }

    fn peek(&self) -> Option<char> {
        self.input.get(self.pos).copied()
    }

    fn at_eof(&self) -> bool {
        self.pos >= self.input.len()
    }

    /// Parsec's `try`.
    fn attempt<T>(&mut self, rule: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        let mark = self.mark();
        let result = rule(self);
        if result.is_err() {
            self.reset(mark);
        }
        result
    }

    /// Parsec's `<|>` chain: later alternatives run only after an empty failure.
    fn choice<T>(&mut self, rules: &[fn(&mut Self) -> PResult<T>]) -> PResult<T> {
        let mark = self.mark();
        for rule in rules {
            match rule(self) {
                Ok(value) => return Ok(value),
                Err(()) if self.pos != mark.pos => return Err(()),
                Err(()) => self.reset(mark),
            }
        }
        Err(())
    }

    /// Runs an optional rule: `Ok(None)` after an empty failure.
    fn optional<T>(&mut self, rule: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<Option<T>> {
        let mark = self.mark();
        match rule(self) {
            Ok(value) => Ok(Some(value)),
            Err(()) if self.pos != mark.pos => Err(()),
            Err(()) => {
                self.reset(mark);
                Ok(None)
            }
        }
    }

    fn many<T>(&mut self, mut rule: impl FnMut(&mut Self) -> PResult<T>) -> PResult<Vec<T>> {
        let mut items = Vec::new();
        loop {
            let mark = self.mark();
            match rule(self) {
                Ok(value) => {
                    items.push(value);
                    if self.pos == mark.pos {
                        break;
                    }
                }
                Err(()) if self.pos != mark.pos => return Err(()),
                Err(()) => {
                    self.reset(mark);
                    return Ok(items);
                }
            }
        }
        Ok(items)
    }

    fn many1<T>(&mut self, mut rule: impl FnMut(&mut Self) -> PResult<T>) -> PResult<Vec<T>> {
        let first = rule(self)?;
        let mut items = self.many(rule)?;
        items.insert(0, first);
        Ok(items)
    }

    fn many_till<T, E>(
        &mut self,
        mut rule: impl FnMut(&mut Self) -> PResult<T>,
        mut end: impl FnMut(&mut Self) -> PResult<E>,
    ) -> PResult<Vec<T>> {
        let mut items = Vec::new();
        while !self.at_end_of_many(&mut end)? {
            items.push(rule(self)?);
        }
        Ok(items)
    }

    fn at_end_of_many<E>(&mut self, mut end: impl FnMut(&mut Self) -> PResult<E>) -> PResult<bool> {
        let mark = self.mark();
        match end(self) {
            Ok(_) => Ok(true),
            Err(()) if self.pos != mark.pos => Err(()),
            Err(()) => {
                self.reset(mark);
                Ok(false)
            }
        }
    }

    /// `many_till` for inlines. They are joined at once, since a list for
    /// each word takes several times the memory of the words.
    fn inlines_till<E>(
        &mut self,
        mut rule: impl FnMut(&mut Self) -> PResult<Inlines>,
        mut end: impl FnMut(&mut Self) -> PResult<E>,
    ) -> PResult<Inlines> {
        let mut inlines = Inlines::default();
        while !self.at_end_of_many(&mut end)? {
            inlines.append(rule(self)?);
        }
        Ok(inlines)
    }

    fn inlines1_till<E>(
        &mut self,
        mut rule: impl FnMut(&mut Self) -> PResult<Inlines>,
        mut end: impl FnMut(&mut Self) -> PResult<E>,
    ) -> PResult<Inlines> {
        self.not_followed_by(&mut end)?;
        let mut inlines = rule(self)?;
        while !self.at_end_of_many(&mut end)? {
            inlines.append(rule(self)?);
        }
        Ok(inlines)
    }

    /// Pandoc's `many1Till`, which first requires `notFollowedBy' end`.
    fn many1_till<T, E>(
        &mut self,
        mut rule: impl FnMut(&mut Self) -> PResult<T>,
        mut end: impl FnMut(&mut Self) -> PResult<E>,
    ) -> PResult<Vec<T>> {
        self.not_followed_by(&mut end)?;
        let first = rule(self)?;
        let mut items = self.many_till(rule, end)?;
        items.insert(0, first);
        Ok(items)
    }

    fn not_followed_by<T>(&mut self, rule: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<()> {
        let mark = self.mark();
        self.speculative += 1;
        let result = rule(self);
        self.speculative -= 1;
        self.reset(mark);
        match result {
            Ok(_) => Err(()),
            Err(()) => Ok(()),
        }
    }

    fn look_ahead<T>(&mut self, rule: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        let mark = self.mark();
        self.speculative += 1;
        let result = rule(self);
        self.speculative -= 1;
        let value = result?;
        self.reset(mark);
        Ok(value)
    }

    fn sep_by1<T, S>(
        &mut self,
        mut rule: impl FnMut(&mut Self) -> PResult<T>,
        mut separator: impl FnMut(&mut Self) -> PResult<S>,
    ) -> PResult<Vec<T>> {
        let mut items = vec![rule(self)?];
        loop {
            let mark = self.mark();
            let next = separator(self).and_then(|_| rule(self));
            match next {
                Ok(value) => items.push(value),
                Err(()) if self.pos != mark.pos => return Err(()),
                Err(()) => {
                    self.reset(mark);
                    return Ok(items);
                }
            }
        }
    }

    fn sep_end_by<T, S>(
        &mut self,
        mut rule: impl FnMut(&mut Self) -> PResult<T>,
        mut separator: impl FnMut(&mut Self) -> PResult<S>,
    ) -> PResult<Vec<T>> {
        let mut items = Vec::new();
        loop {
            match self.optional(&mut rule)? {
                Some(value) => items.push(value),
                None => return Ok(items),
            }
            if self.optional(&mut separator)?.is_none() {
                return Ok(items);
            }
        }
    }

    fn satisfy(&mut self, predicate: impl FnOnce(char) -> bool) -> PResult<char> {
        match self.peek() {
            Some(ch) if predicate(ch) => {
                self.pos += 1;
                Ok(ch)
            }
            _ => Err(()),
        }
    }

    fn char(&mut self, expected: char) -> PResult<char> {
        self.satisfy(|ch| ch == expected)
    }

    fn any_char(&mut self) -> PResult<char> {
        self.satisfy(|_| true)
    }

    fn none_of(&mut self, excluded: &str) -> PResult<char> {
        self.satisfy(|ch| !excluded.contains(ch))
    }

    /// Parsec's `string`: a partial match fails after consuming input.
    fn string(&mut self, literal: &str) -> PResult<()> {
        for expected in literal.chars() {
            self.char(expected)?;
        }
        Ok(())
    }

    fn newline(&mut self) -> PResult<char> {
        self.char('\n')
    }

    fn space_char(&mut self) -> PResult<char> {
        self.satisfy(|ch| ch == ' ' || ch == '\t')
    }

    fn nonspace_char(&mut self) -> PResult<char> {
        self.satisfy(|ch| !matches!(ch, ' ' | '\t' | '\n' | '\r'))
    }

    fn skip_spaces(&mut self) -> PResult<()> {
        self.many(Self::space_char).map(drop)
    }

    /// Parsec's `spaces` (Haskell `isSpace`).
    fn spaces(&mut self) -> PResult<()> {
        self.many(|parser| parser.satisfy(haskell_is_space))
            .map(drop)
    }

    fn eof(&mut self) -> PResult<()> {
        if self.at_eof() { Ok(()) } else { Err(()) }
    }

    fn blankline(&mut self) -> PResult<()> {
        self.attempt(|parser| {
            parser.skip_spaces()?;
            parser.newline().map(drop)
        })
    }

    /// Pandoc's `anyLine`: the rest of the line, consuming its newline.
    fn any_line(&mut self) -> PResult<String> {
        let start = self.pos;
        let end = self.input[start..]
            .iter()
            .position(|ch| *ch == '\n')
            .map_or(self.input.len(), |offset| start + offset);
        let line = self.input[start..end].iter().collect();
        self.pos = (end + 1).min(self.input.len());
        Ok(line)
    }

    /// Pandoc's `parseFromString`: parse `text` as a separate input, then
    /// skip trailing whitespace and discard whatever remains.
    fn parse_from_string<T>(
        &mut self,
        text: &str,
        rule: impl FnOnce(&mut Self) -> PResult<T>,
    ) -> PResult<T> {
        let input = std::mem::replace(&mut self.input, text.chars().collect());
        let pos = std::mem::replace(&mut self.pos, 0);
        let memo = std::mem::take(&mut self.memo);
        let marks = std::mem::take(&mut self.marks);
        let result = rule(self).and_then(|value| self.spaces().map(|()| value));
        self.input = input;
        self.pos = pos;
        self.memo = memo;
        self.marks = marks;
        result
    }

    // ---- Blocks -------------------------------------------------------------

    fn document(&mut self) -> PResult<Vec<Block>> {
        let mut blocks = Vec::new();
        loop {
            self.memo.clear();
            let mark = self.mark();
            match self.block() {
                Ok(parsed) => {
                    blocks.extend(parsed);
                    if self.pos == mark.pos {
                        break;
                    }
                }
                Err(()) if self.pos != mark.pos => return Err(()),
                Err(()) => {
                    self.reset(mark);
                    break;
                }
            }
        }
        self.spaces()?;
        self.eof()?;
        Ok(blocks)
    }

    fn block(&mut self) -> PResult<Vec<Block>> {
        let result = self.choice(&[
            |parser| {
                parser.many1(Self::blankline)?;
                Ok(Vec::new())
            },
            Self::block_elements,
            Self::para,
        ])?;
        self.many(Self::blankline)?;
        Ok(result)
    }

    fn block_elements(&mut self) -> PResult<Vec<Block>> {
        self.choice(&[
            Self::table,
            Self::horizontal_rule,
            Self::header,
            Self::mixed_list,
            Self::definition_list,
            Self::code_macro,
        ])
    }

    fn horizontal_rule(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|parser| {
            parser.string("----")?;
            parser.many(|parser| parser.char('-'))?;
            parser.newline()?;
            Ok(vec![Block::HorizontalRule])
        })
    }

    fn header(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|parser| {
            let level = parser.many1(|parser| parser.char('!'))?.len();
            if level > 6 {
                return Err(());
            }
            parser.skip_spaces()?;
            let content = parser.inlines_till(Self::inline, Self::newline)?;
            let content = content.trimmed().0;
            let identifier = if parser.speculative > 0 {
                String::new()
            } else {
                parser
                    .identifiers
                    .register(parser.identifier_options, &content)
            };
            Ok(vec![Block::Header(
                level as i64,
                Attr {
                    identifier,
                    ..Attr::empty()
                },
                content,
            )])
        })
    }

    fn table(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|parser| {
            parser.string("||")?;
            let rows = parser.sep_by1(Self::table_row, |parser| {
                parser.attempt(|parser| {
                    let mark = parser.mark();
                    match parser.string("\n") {
                        Ok(()) => Ok(()),
                        Err(()) if parser.pos != mark.pos => Err(()),
                        Err(()) => {
                            parser.string("||")?;
                            parser.not_followed_by(|parser| parser.string("\n"))
                        }
                    }
                })
            })?;
            parser.string("||")?;
            parser.newline()?;
            Ok(vec![simple_table(rows)])
        })
    }

    fn table_row(&mut self) -> PResult<Vec<Vec<Block>>> {
        self.attempt(|parser| {
            parser.sep_by1(
                |parser| {
                    let cell: String = parser
                        .many1(|parser| parser.none_of("\n|"))?
                        .into_iter()
                        .collect();
                    let parsed =
                        parser.parse_from_string(&cell, |parser| parser.many1(Self::inline))?;
                    Ok(plain(Inlines::concat(parsed)))
                },
                |parser| {
                    parser.attempt(|parser| {
                        parser.string("|")?;
                        parser
                            .not_followed_by(|parser| parser.satisfy(|ch| ch == '|' || ch == '\n'))
                    })
                },
            )
        })
    }

    fn mixed_list(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|parser| {
            let items = parser.many1(Self::list_item)?;
            let tree = span_fold_up_list(
                ListNesting {
                    kind: ListType::None,
                    depth: 0,
                },
                &items,
            );
            Ok(fix_list_nesting(tree).into_iter().flatten().collect())
        })
    }

    fn list_item(&mut self) -> PResult<(ListNesting, Vec<Block>)> {
        self.choice(&[
            |parser| parser.marked_item('*', ListType::Bullet),
            |parser| parser.marked_item('#', ListType::Numbered),
        ])
    }

    fn marked_item(&mut self, marker: char, kind: ListType) -> PResult<(ListNesting, Vec<Block>)> {
        self.attempt(|parser| {
            let depth = parser.many1(|parser| parser.char(marker))?.len();
            parser.many(|parser| parser.char(' '))?;
            let content = parser.list_item_line(depth)?;
            Ok((ListNesting { kind, depth }, plain(content)))
        })
    }

    fn list_item_line(&mut self, nest: usize) -> PResult<Inlines> {
        let line = self.list_line_content(nest)?;
        let mut parsed = self.parse_from_string(&line, |parser| parser.many1(Self::inline))?;
        while parsed.last().is_some_and(Inlines::is_space) {
            parsed.pop();
        }
        Ok(Inlines::concat(parsed))
    }

    /// A list line plus its `+`-prefixed continuation lines, each with
    /// trailing spaces removed and a newline appended.
    fn list_line_content(&mut self, nest: usize) -> PResult<String> {
        let prefix = "+".repeat(nest);
        let mut line = String::new();
        loop {
            line.push_str(self.any_line()?.trim_end_matches(' '));
            line.push('\n');
            if self.optional(|parser| parser.string(&prefix))?.is_none() {
                return Ok(line);
            }
        }
    }

    fn definition_list(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|parser| {
            let items = parser.many1(|parser| {
                parser.skip_spaces()?;
                parser.char(';')?;
                // A term reaches to the next colon, over any number of lines.
                let marks = &parser.marks;
                marks.next(&parser.input, ":", parser.pos).ok_or(())?;
                parser.skip_spaces()?;
                let term = parser.inlines1_till(Self::inline, |parser| {
                    parser.char(':')?;
                    parser.skip_spaces()
                })?;
                let line = parser.list_item_line(1)?;
                Ok((term.0, vec![plain(line)]))
            })?;
            Ok(vec![Block::DefinitionList(items)])
        })
    }

    fn code_macro(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|parser| {
            parser.string("{CODE(")?;
            let attributes =
                parser.attempt(|parser| parser.sep_end_by(Self::macro_attribute, Self::spaces))?;
            parser.string(")}")?;
            let body: String = parser
                .many_till(Self::any_char, |parser| {
                    parser.attempt(|parser| parser.string("{CODE}"))
                })?
                .into_iter()
                .collect();
            parser.newline()?;
            let attr = if attributes.is_empty() {
                Attr::empty()
            } else {
                let lookup = |key: &str| {
                    attributes
                        .iter()
                        .find(|(name, _)| name == key)
                        .map(|(_, value)| value.as_str())
                };
                let mut classes = Vec::new();
                if let Some(colors) = lookup("colors") {
                    classes.push(colors.to_owned());
                }
                if lookup("ln") != Some("0") {
                    classes.push("numberLines".to_owned());
                }
                Attr {
                    identifier: String::new(),
                    classes,
                    key_values: attributes,
                }
            };
            Ok(vec![Block::CodeBlock(attr, body)])
        })
    }

    fn macro_attribute(&mut self) -> PResult<(String, String)> {
        self.attempt(|parser| {
            let key: String = parser
                .many1(|parser| parser.none_of("=)"))?
                .into_iter()
                .collect();
            parser.char('=')?;
            parser.optional(|parser| parser.char('"'))?;
            let value: String = parser
                .many1(|parser| parser.none_of(" )\""))?
                .into_iter()
                .collect();
            parser.optional(|parser| parser.char('"'))?;
            Ok((key, value))
        })
    }

    fn para(&mut self) -> PResult<Vec<Block>> {
        let content = self.inlines1_till(Self::inline, Self::end_of_para_element)?;
        if content.0.iter().all(|inline| *inline == Inline::Space) {
            Ok(Vec::new())
        } else {
            Ok(vec![Block::Para(content.trimmed().0)])
        }
    }

    fn end_of_para_element(&mut self) -> PResult<()> {
        self.look_ahead(|parser| {
            parser.choice(&[
                |parser| {
                    parser.attempt(|parser| {
                        parser.many(Self::blankline)?;
                        parser.skip_spaces()?;
                        parser.eof()
                    })
                },
                |parser| {
                    parser.attempt(|parser| {
                        parser.blankline()?;
                        parser.many1(Self::blankline).map(drop)
                    })
                },
                |parser| {
                    parser.attempt(|parser| {
                        parser.blankline()?;
                        parser.many(Self::blankline)?;
                        parser.block_elements().map(drop)
                    })
                },
            ])
        })
    }

    // ---- Inlines ------------------------------------------------------------

    fn inline(&mut self) -> PResult<Inlines> {
        let key = (self.pos, self.allow_links);
        if let Some(entry) = self.memo.get(&key) {
            return match entry {
                Some((inlines, end)) => {
                    self.pos = *end;
                    Ok(inlines.clone())
                }
                None => Err(()),
            };
        }
        if self.fatal.is_some() {
            return Err(());
        }
        if self.depth >= MAX_INLINE_DEPTH {
            self.fatal = Some(ParseFailure::TooDeep);
            return Err(());
        }
        self.depth += 1;
        let result = self.choice(&[
            Self::whitespace,
            Self::noparse,
            |parser| {
                parser
                    .enclosed_inlines("__")
                    .map(|i| Inlines::one(Inline::Strong(i.0)))
            },
            |parser| {
                parser
                    .enclosed_inlines("''")
                    .map(|i| Inlines::one(Inline::Emph(i.0)))
            },
            |parser| {
                parser.attempt(|parser| {
                    parser.string("~hs~")?;
                    Ok(Inlines::str(
                        " NOT SUPPORTED BEGIN: ~hs~ (non-breaking space) :END ",
                    ))
                })
            },
            Self::image,
            Self::html_comment,
            |parser| {
                parser
                    .enclosed_inlines("--")
                    .map(|i| Inlines::one(Inline::Strikeout(i.0)))
            },
            |parser| {
                parser.attempt(|parser| {
                    let text = parser.between_string("-+", End::Literal("+-"))?;
                    Ok(Inlines::one(Inline::Code(
                        Attr::empty(),
                        from_entities(&text),
                    )))
                })
            },
            |parser| parser.make_link("((", ")|", "))"),
            Self::not_external_link,
            |parser| parser.make_link("[", "]|", "]"),
            |parser| {
                parser.attempt(|parser| {
                    let text = parser.between_string("{TAG(tag=>sup)}", End::Literal("{TAG}"))?;
                    Ok(Inlines::one(Inline::Superscript(
                        Inlines::text(&from_entities(&text)).0,
                    )))
                })
            },
            |parser| {
                parser
                    .script_macro("{SUP(", "{SUP}")
                    .map(|i| Inlines::one(Inline::Superscript(i.0)))
            },
            |parser| {
                parser.attempt(|parser| {
                    let text = parser.between_string("{TAG(tag=>sub)}", End::Literal("{TAG}"))?;
                    Ok(Inlines::one(Inline::Subscript(
                        Inlines::text(&from_entities(&text)).0,
                    )))
                })
            },
            |parser| {
                parser
                    .script_macro("{SUB(", "{SUB}")
                    .map(|i| Inlines::one(Inline::Subscript(i.0)))
            },
            Self::escaped_char,
            |parser| parser.unsupported_span("~~", "~\n", "~~", "~~ (colored)"),
            |parser| parser.unsupported_span("::", ":\n", "::", ":: (centered)"),
            |parser| {
                parser
                    .enclosed_inlines("===")
                    .map(|i| Inlines::one(Inline::Underline(i.0)))
            },
            |parser| parser.unsupported_span("^", "^\n", "^", "^ (boxed)"),
            |parser| {
                parser.attempt(|parser| {
                    parser.string("%%%")?;
                    Ok(Inlines::one(Inline::LineBreak))
                })
            },
            Self::str_inline,
            |parser| {
                parser
                    .nonspace_char()
                    .map(|ch| Inlines::str(ch.to_string()))
            },
        ]);
        self.depth -= 1;
        // Remembering words and spaces takes more than reading them again.
        let is_plain = self
            .input
            .get(key.0)
            .is_some_and(|ch| ch.is_alphanumeric() || ch.is_whitespace());
        if self.fatal.is_none() && !is_plain {
            let entry = result
                .as_ref()
                .ok()
                .map(|inlines| (inlines.clone(), self.pos));
            self.memo.insert(key, entry);
        }
        result
    }

    fn whitespace(&mut self) -> PResult<Inlines> {
        let mark = self.mark();
        let line_break = self.attempt(|parser| {
            parser.skip_spaces()?;
            parser.newline()?;
            parser.not_followed_by(Self::newline)
        });
        match line_break {
            Ok(()) => Ok(Inlines::space()),
            Err(()) => {
                self.reset(mark);
                self.attempt(|parser| {
                    parser.many1(Self::space_char)?;
                    Ok(Inlines::space())
                })
            }
        }
    }

    fn noparse(&mut self) -> PResult<Inlines> {
        self.attempt(|parser| {
            parser.string("~np~")?;
            let body: String = parser
                .many_till(Self::any_char, |parser| parser.string("~/np~"))?
                .into_iter()
                .collect();
            Ok(Inlines::str(body))
        })
    }

    fn html_comment(&mut self) -> PResult<Inlines> {
        self.attempt(|parser| {
            parser.string("~hc~")?;
            let inner: String = parser
                .many1(|parser| parser.none_of("~"))?
                .into_iter()
                .collect();
            parser.string("~/hc~")?;
            Ok(Inlines::str(format!(
                " NOT SUPPORTED: ~hc~ (html comment opener) BEGIN: {inner} ~/hc~ :END "
            )))
        })
    }

    fn unsupported_span(
        &mut self,
        open: &str,
        excluded: &str,
        close: &str,
        label: &str,
    ) -> PResult<Inlines> {
        self.attempt(|parser| {
            parser.string(open)?;
            let inner: String = parser
                .many1(|parser| parser.none_of(excluded))?
                .into_iter()
                .collect();
            parser.string(close)?;
            Ok(Inlines::str(format!(
                " NOT SUPPORTED: {label} BEGIN: {open}{inner}{close} :END "
            )))
        })
    }

    fn escaped_char(&mut self) -> PResult<Inlines> {
        self.attempt(|parser| {
            parser.char('~')?;
            let digits = parser.many1(|parser| parser.satisfy(|ch| ch.is_ascii_digit()))?;
            parser.char('~')?;
            // Haskell's `read :: Int` wraps modulo 2^64.
            let value = digits.iter().fold(0u64, |value, digit| {
                value
                    .wrapping_mul(10)
                    .wrapping_add(u64::from(*digit as u8 - b'0'))
            }) as i64;
            match u32::try_from(value).ok().filter(|code| *code <= 0x10FFFF) {
                Some(code) => Ok(Inlines::str(
                    char::from_u32(code).unwrap_or('\u{FFFD}').to_string(),
                )),
                None => {
                    parser.fatal = Some(ParseFailure::InvalidCharacterEscape(value));
                    Err(())
                }
            }
        })
    }

    fn str_inline(&mut self) -> PResult<Inlines> {
        let mark = self.mark();
        match self.many1(|parser| parser.satisfy(char::is_alphanumeric)) {
            Ok(chars) => Ok(Inlines::str(chars.into_iter().collect::<String>())),
            Err(()) => {
                self.reset(mark);
                self.character_reference().map(Inlines::str)
            }
        }
    }

    /// Pandoc's `characterReference`: `&name;` resolved through the entity table.
    fn character_reference(&mut self) -> PResult<String> {
        self.attempt(|parser| {
            parser.char('&')?;
            let end = reference_end(&parser.input, parser.pos).ok_or(())?;
            let name: String = parser.input[parser.pos..end].iter().collect();
            parser.pos = end + 1;
            lookup_entity(&name).ok_or(())
        })
    }

    fn not_external_link(&mut self) -> PResult<Inlines> {
        self.attempt(|parser| {
            parser.string("[[")?;
            let body: String = parser
                .many(|parser| parser.none_of("\n[]"))?
                .into_iter()
                .collect();
            parser.string("]")?;
            Ok(Inlines::text(&format!("[[{body}]")))
        })
    }

    fn make_link(&mut self, start: &str, middle: &str, end: &'static str) -> PResult<Inlines> {
        self.attempt(|parser| {
            if !parser.allow_links {
                return Err(());
            }
            parser.allow_links = false;
            parser.string(start)?;
            let line_end = parser.marks.next(&parser.input, "\n", parser.pos);
            let bar = parser.marks.next(&parser.input, "|", parser.pos);
            let close = parser
                .marks
                .next(&parser.input, end, parser.pos)
                .ok_or(())?;
            // The target cannot reach over a line end, only the label can.
            if line_end.is_some_and(|line| line < close && bar.is_none_or(|bar| line < bar)) {
                return Err(());
            }
            let mut url_excluded = middle.to_owned();
            url_excluded.push('\n');
            let url: String = parser
                .many1(|parser| parser.none_of(&url_excluded))?
                .into_iter()
                .collect();
            let segment = |parser: &mut Self| -> PResult<String> {
                parser.char('|')?;
                Ok(parser
                    .many(|parser| parser.none_of(middle))?
                    .into_iter()
                    .collect())
            };
            let first = parser.optional(segment)?.unwrap_or_else(|| url.clone());
            let second = parser.optional(segment)?.unwrap_or_default();
            parser.string(end)?;
            let (title, anchor) = if second.is_empty() {
                (first, String::new())
            } else {
                (second, first)
            };
            let parsed = parser.parse_from_string(&title, |parser| parser.many1(Self::inline))?;
            parser.allow_links = true;
            Ok(Inlines::one(Inline::Link(
                Attr::empty(),
                Inlines::concat(parsed).0,
                Target {
                    url: format!("{url}{anchor}"),
                    title: String::new(),
                },
            )))
        })
    }

    fn image(&mut self) -> PResult<Inlines> {
        self.attempt(|parser| {
            parser.string("{img ")?;
            let first = parser.image_attribute()?;
            let mut attributes = vec![first];
            attributes.extend(parser.sep_end_rest(Self::image_attribute)?);
            parser.string("}")?;
            let lookup = |key: &str| {
                attributes
                    .iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| value.clone())
            };
            let Some(source) = lookup("src") else {
                let printed = attributes
                    .iter()
                    .map(|(key, value)| format!("{key}=\"{value}\""))
                    .collect::<Vec<_>>()
                    .join(" ");
                return Ok(Inlines::str(format!(
                    " NOT SUPPORTED: image without src attribute BEGIN: {{img {printed}}} :END "
                )));
            };
            let title = lookup("desc").unwrap_or_else(|| source.clone());
            let alt = lookup("alt").unwrap_or_else(|| title.clone());
            let classes = attributes
                .iter()
                .filter(|(_, value)| value.is_empty() || value == "y")
                .map(|(key, _)| key.clone())
                .collect();
            Ok(Inlines::one(Inline::Image(
                Attr {
                    identifier: String::new(),
                    classes,
                    key_values: attributes,
                },
                vec![Inline::Str(alt)],
                Target { url: source, title },
            )))
        })
    }

    /// The tail of `sepEndBy1 rule spaces` after its first item.
    fn sep_end_rest<T>(&mut self, rule: fn(&mut Self) -> PResult<T>) -> PResult<Vec<T>> {
        self.spaces()?;
        self.sep_end_by(rule, Self::spaces)
    }

    fn image_attribute(&mut self) -> PResult<(String, String)> {
        self.attempt(|parser| {
            let key: String = parser
                .many1(|parser| parser.none_of("=} \t\n"))?
                .into_iter()
                .collect();
            parser.char('=')?;
            parser.optional(|parser| parser.char('"'))?;
            let value: String = parser
                .many1(|parser| parser.none_of("}\"\n"))?
                .into_iter()
                .collect();
            parser.optional(|parser| parser.char('"'))?;
            parser.optional(|parser| parser.char(','))?;
            Ok((key, value))
        })
    }

    fn script_macro(&mut self, open: &str, close: &str) -> PResult<Inlines> {
        self.attempt(|parser| {
            parser.string(open)?;
            parser.many_till(Self::any_char, |parser| parser.string(")}"))?;
            let body: String = parser
                .many_till(Self::any_char, |parser| parser.string(close))?
                .into_iter()
                .collect();
            Ok(Inlines::text(&body))
        })
    }

    fn run_end(&mut self, end: End) -> PResult<()> {
        match end {
            End::Literal(literal) => self.string(literal),
            End::Enclosed(separator) => self.attempt(|parser| {
                parser.string(separator)?;
                parser.end_marker()
            }),
        }
    }

    fn end_marker(&mut self) -> PResult<()> {
        self.look_ahead(|parser| match parser.peek() {
            None => Ok(()),
            Some(ch) if " \t\n.,!?:)|'_".contains(ch) => Ok(()),
            Some(_) => Err(()),
        })
    }

    /// `enclosed sep nestedInlines`.
    fn enclosed_inlines(&mut self, separator: &'static str) -> PResult<Inlines> {
        let end = End::Enclosed(separator);
        self.attempt(|parser| {
            parser.string(separator)?;
            parser.not_followed_by(Self::whitespace)?;
            parser.inlines1_till(
                |parser| parser.nested_inline(end),
                |parser| parser.run_end(end),
            )
        })
    }

    fn nested_inline(&mut self, end: End) -> PResult<Inlines> {
        let mark = self.mark();
        let inner_space = self.attempt(|parser| {
            let space = parser.whitespace()?;
            parser.not_followed_by(|parser| parser.run_end(end))?;
            Ok(space)
        });
        match inner_space {
            Ok(space) => Ok(space),
            Err(()) => {
                self.reset(mark);
                self.not_followed_by(Self::whitespace)?;
                self.inline()
            }
        }
    }

    /// `between start end nestedString` where `start` is a literal.
    fn between_string(&mut self, start: &str, end: End) -> PResult<String> {
        self.string(start)?;
        self.not_followed_by(Self::whitespace)?;
        let parts = self.many1_till(
            |parser| {
                let mark = parser.mark();
                let inner_space = parser.attempt(|parser| {
                    let spaces: String = parser.many1(Self::space_char)?.into_iter().collect();
                    parser.not_followed_by(|parser| parser.run_end(end))?;
                    Ok(spaces)
                });
                match inner_space {
                    Ok(spaces) => Ok(spaces),
                    Err(()) => {
                        parser.reset(mark);
                        parser.nonspace_char().map(String::from)
                    }
                }
            },
            |parser| parser.run_end(end),
        )?;
        Ok(parts.concat())
    }
}

fn plain(inlines: Inlines) -> Vec<Block> {
    if inlines.0.is_empty() {
        Vec::new()
    } else {
        vec![Block::Plain(inlines.0)]
    }
}

fn empty_cell(blocks: Vec<Block>) -> Cell {
    Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks,
    }
}

/// `B.simpleTable` with one empty header cell per first-row column; the
/// builder pads every row to the widest row.
fn simple_table(rows: Vec<Vec<Vec<Block>>>) -> Block {
    let header_width = rows.first().map_or(0, Vec::len);
    let width = rows
        .iter()
        .map(Vec::len)
        .chain(std::iter::once(header_width))
        .max()
        .unwrap_or(0);
    let row = |cells: Vec<Vec<Block>>| {
        let mut cells: Vec<Cell> = cells.into_iter().map(empty_cell).collect();
        let filled = crate::table_fill::row_width(cells.len(), width);
        cells.resize_with(filled, || empty_cell(Vec::new()));
        Row {
            attr: Attr::empty(),
            cells,
        }
    };
    let header = vec![vec![Block::Plain(vec![Inline::Str(String::new())])]; header_width];
    Block::Table(Box::new(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: vec![
            ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            };
            width
        ],
        head: TableHead {
            attr: Attr::empty(),
            rows: if header_width == 0 {
                Vec::new()
            } else {
                vec![row(header)]
            },
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: rows.into_iter().map(row).collect(),
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    }))
}

fn list_block(kind: ListType, items: Vec<Vec<Block>>) -> Option<Block> {
    match kind {
        ListType::None => None,
        ListType::Bullet => Some(Block::BulletList(items)),
        ListType::Numbered => Some(Block::OrderedList(
            ListAttributes {
                start: 1,
                style: ListNumberStyle::DefaultStyle,
                delimiter: ListNumberDelimiter::DefaultDelim,
            },
            items,
        )),
    }
}

/// The reference reader's list tree builder: each item absorbs the following
/// items that are deeper or of identical type and depth.
///
/// An item at the enclosing nesting contributes itself followed by the rest
/// of the run, so only a change of nesting recurses; recursion depth is
/// bounded by the marker depth.
fn span_fold_up_list(upper: ListNesting, items: &[(ListNesting, Vec<Block>)]) -> Vec<Vec<Block>> {
    let mut result = Vec::new();
    let mut rest = items;
    while let Some(((current, content), after)) = rest.split_first() {
        if *current == upper {
            result.push(content.clone());
            rest = after;
            continue;
        }
        let split = after
            .iter()
            .position(|(nesting, _)| !(current.depth < nesting.depth || current == nesting))
            .unwrap_or(after.len());
        let (inner, outer) = after.split_at(split);
        let mut tree = vec![content.clone()];
        tree.extend(span_fold_up_list(*current, inner));
        result.extend(list_wrap(upper, *current, tree));
        rest = outer;
    }
    result
}

fn list_wrap(upper: ListNesting, current: ListNesting, tree: Vec<Vec<Block>>) -> Vec<Vec<Block>> {
    if upper == current {
        tree
    } else {
        list_block(current.kind, tree).map_or_else(Vec::new, |block| vec![vec![block]])
    }
}

/// Appends an item that is itself a list to the item before it.
fn fix_list_nesting(items: Vec<Vec<Block>>) -> Vec<Vec<Block>> {
    let mut items = items.into_iter();
    let Some(mut current) = items.next() else {
        return Vec::new();
    };
    let mut result = Vec::new();
    for next in items {
        if matches!(
            next.first(),
            Some(Block::BulletList(_) | Block::OrderedList(_, _))
        ) {
            current = recurse_on_list(current);
            current.extend(recurse_on_list(next));
        } else {
            result.push(recurse_on_list(current));
            current = next;
        }
    }
    result.push(recurse_on_list(current));
    result
}

fn recurse_on_list(item: Vec<Block>) -> Vec<Block> {
    if item.len() != 1 {
        return item;
    }
    match item.into_iter().next() {
        Some(Block::BulletList(items)) => vec![Block::BulletList(fix_list_nesting(items))],
        Some(Block::OrderedList(attributes, items)) => {
            vec![Block::OrderedList(attributes, fix_list_nesting(items))]
        }
        Some(block) => vec![block],
        None => Vec::new(),
    }
}

/// Pandoc's `lookupEntity` for a reference body without `&` and `;`.
fn lookup_entity(name: &str) -> Option<String> {
    if let Some(number) = name.strip_prefix('#') {
        let (digits, radix) = match number.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16),
            None => (number, 10),
        };
        if digits.is_empty() || !digits.chars().all(|ch| ch.is_digit(radix)) {
            return None;
        }
        let value = digits.chars().try_fold(0u32, |value, ch| {
            value
                .checked_mul(radix)
                .and_then(|value| value.checked_add(ch.to_digit(radix).unwrap_or(0)))
        });
        let ch = value
            .filter(|value| *value != 0)
            .and_then(char::from_u32)
            .unwrap_or('\u{FFFD}');
        return Some(ch.to_string());
    }
    named_character_reference(name).map(str::to_owned)
}

/// Pandoc's `fromEntities`: decode references, with or without `;`.
fn from_entities(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        let after = &rest[index + 1..];
        let name_end = after
            .find(|ch: char| haskell_is_space(ch) || ch == ';')
            .unwrap_or(after.len());
        let name = &after[..name_end];
        let remainder = after[name_end..]
            .strip_prefix(';')
            .unwrap_or(&after[name_end..]);
        match lookup_entity(name) {
            Some(decoded) => {
                out.push_str(&decoded);
                rest = remainder;
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}
