//! User-defined macros, environments and conditionals.
use super::error;
use super::parser::{Miss, Mistake, Parsed, Parser};
use super::tokens::{Kind, Token};
use std::rc::Rc;

/// Expansions in a row that yield no token before a macro counts as a loop.
const MAX_CHAIN: usize = 10_000;
const MAX_EXPANDED_TOKENS: usize = 6_000_000;
const DEFINITIONS: &[&str] = &[
    "newcommand",
    "renewcommand",
    "providecommand",
    "DeclareRobustCommand",
    "DeclareMathOperator",
    "NewDocumentCommand",
    "RenewDocumentCommand",
    "ProvideDocumentCommand",
    "DeclareDocumentCommand",
    "newenvironment",
    "renewenvironment",
    "provideenvironment",
    "def",
    "gdef",
    "edef",
    "xdef",
    "let",
    "global",
];

#[derive(Debug)]
pub(super) struct Macro {
    arguments: Arguments,
    body: Vec<Token>,
}

#[derive(Debug)]
pub(super) struct Environment {
    begin: Macro,
    end: Vec<Token>,
    /// Where its definition is.
    start: usize,
}

#[derive(Debug)]
enum Arguments {
    Count(usize, Option<Vec<Token>>),
    /// The parameter text of `\def`.
    Pattern(Vec<Token>),
    Document(Vec<Argument>),
}

/// An argument of `\NewDocumentCommand`.
#[derive(Debug)]
enum Argument {
    Mandatory,
    Optional(Option<Vec<Token>>),
    Star,
}

pub(super) fn is_definition(name: &str) -> bool {
    DEFINITIONS.contains(&name)
}

/// Primitive conditionals, which `\fi` closes.
fn is_conditional(name: &str) -> bool {
    matches!(
        name,
        "if" | "ifcase"
            | "ifcat"
            | "ifcsname"
            | "ifdefined"
            | "ifdim"
            | "ifeof"
            | "iffalse"
            | "ifhbox"
            | "ifhmode"
            | "ifinner"
            | "ifmmode"
            | "ifnum"
            | "ifodd"
            | "iftrue"
            | "ifvbox"
            | "ifvmode"
            | "ifvoid"
            | "ifx"
    )
}

impl Parser<'_> {
    /// Replace the control sequence at the front of the input if it is a
    /// macro or a conditional. Returns whether the input changed.
    pub(super) fn expand(&mut self, token: Token) -> Parsed<bool> {
        let name = token.name(&self.text);
        let definition = self.macros.get(name).cloned();
        if let Some(definition) = definition {
            let name = name.to_owned();
            let used_at = self.input.expansion().unwrap_or(self.place(token));
            if self.is_source(token) {
                self.last_expansion = self.place(token);
            }
            self.count_expansion(&name)?;
            let recording = std::mem::take(&mut self.recording);
            self.input.next();
            let arguments = self.arguments(&definition.arguments);
            self.recording = recording;
            let mut tokens = substitute(&definition.body, &arguments?);
            self.part_from_word(&mut tokens);
            self.insert(tokens, Some(used_at))?;
            return Ok(true);
        }
        match name {
            "begin" | "end" if !self.environments.is_empty() => self.expand_environment(token),
            "iftrue" => self.open_conditional(true),
            "iffalse" | "ifmmode" => self.open_conditional(false),
            "else" if self.open_conditionals > 0 => {
                self.input.next();
                self.open_conditionals -= 1;
                self.skip_branch(false);
                Ok(true)
            }
            "fi" if self.open_conditionals > 0 => {
                self.input.next();
                self.open_conditionals -= 1;
                Ok(true)
            }
            _ if self.switches.is_empty() => Ok(false),
            _ => {
                if let Some(&value) = name.strip_prefix("if").and_then(|n| self.switches.get(n)) {
                    return self.open_conditional(value);
                }
                for value in [true, false] {
                    if let Some(switch) = name
                        .strip_suffix(if value { "true" } else { "false" })
                        .and_then(|switch| self.switches.get_mut(switch))
                    {
                        *switch = value;
                        self.input.next();
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }

    /// `\expandafter`: expand the token after the next one first. As in the
    /// reference, the next token and the expansion are then read again as one
    /// piece of text.
    pub(super) fn expand_after(&mut self) -> Parsed<()> {
        let used_at = self.next_place();
        let Some(first) = self.next_raw()? else {
            return Ok(());
        };
        let Some(second) = self.peek_raw() else {
            return Ok(());
        };
        let definition = self.macros.get(self.name(second)).cloned();
        let Some(definition) = definition else {
            self.input.push(vec![first]);
            return Ok(());
        };
        self.input.next();
        let arguments = self.arguments(&definition.arguments)?;
        let expansion = substitute(&definition.body, &arguments);
        let text = first.text(&self.text).trim_end().to_owned() + &self.source(&expansion);
        self.expanded_tokens += expansion.len();
        let tokens = self.synthesize(&text);
        self.insert(tokens, Some(used_at))
    }

    fn count_expansion(&mut self, name: &str) -> Parsed<()> {
        self.expansion_chain += 1;
        if self.expansion_chain > MAX_CHAIN {
            return Err(Miss::Fatal(error(format!(
                "macro \\{name} expands in a loop: nesting exceeds {MAX_CHAIN}"
            ))));
        }
        Ok(())
    }

    /// Put a blank after the command that an expansion ends with if a word
    /// follows, which would else become a part of its name.
    fn part_from_word(&mut self, tokens: &mut [Token]) {
        if let Some(last) = tokens.last_mut()
            && last.kind == Kind::Control
            && last
                .text(&self.text)
                .ends_with(|ch: char| ch.is_alphabetic())
            && self.peek_raw().is_some_and(|next| next.kind == Kind::Word)
        {
            let parted = format!("{} ", last.text(&self.text));
            *last = self.synthesize(&parted)[0];
        }
    }

    fn insert(&mut self, tokens: Vec<Token>, used_at: Option<usize>) -> Parsed<()> {
        self.expanded_tokens += tokens.len();
        if self.expanded_tokens > MAX_EXPANDED_TOKENS {
            return Err(Miss::Fatal(error(format!(
                "macro expansion exceeds {MAX_EXPANDED_TOKENS} tokens"
            ))));
        }
        self.input.push_expansion(tokens, used_at);
        Ok(())
    }

    fn open_conditional(&mut self, value: bool) -> Parsed<bool> {
        if !value && self.unclosed_conditional {
            return Ok(false);
        }
        let position = self.save();
        self.input.next();
        if value {
            self.open_conditionals += 1;
            return Ok(true);
        }
        match self.skip_branch(true) {
            Some(at_else) => self.open_conditionals += usize::from(at_else),
            None => {
                self.restore(position);
                self.unclosed_conditional |= !self.detached;
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Skip a branch that does not apply. Returns whether it ended at `\else`,
    /// or nothing if it does not end.
    fn skip_branch(&mut self, stop_at_else: bool) -> Option<bool> {
        let mut depth = 0usize;
        while let Some(token) = self.input.next() {
            match token.name(&self.text) {
                "fi" if depth == 0 => return Some(false),
                "fi" => depth -= 1,
                "else" if depth == 0 && stop_at_else => return Some(true),
                name if is_conditional(name)
                    || name
                        .strip_prefix("if")
                        .is_some_and(|name| self.switches.contains_key(name)) =>
                {
                    depth += 1;
                }
                _ => {}
            }
        }
        None
    }

    /// Replace `\begin{name}` or `\end{name}` of a user-defined environment
    /// by its definition. The environment forms a group.
    fn expand_environment(&mut self, token: Token) -> Parsed<bool> {
        let position = self.save();
        let used_at = self.next_place();
        let begins = token.name(&self.text) == "begin";
        self.input.next();
        let mut name = None::<String>;
        while let Some(token) = self.input.next() {
            let text = token.text(&self.text);
            match &mut name {
                None if text == "{" => name = Some(String::new()),
                None if token.kind == Kind::Space => {}
                Some(name) if text != "}" && name.len() < 256 => name.push_str(text),
                _ => break,
            }
        }
        let Some(definition) = name.and_then(|name| self.environments.get(&name).cloned()) else {
            self.restore(position);
            return Ok(false);
        };
        let body = if begins {
            &definition.begin.body
        } else {
            &definition.end
        };
        // Its `\begin` or `\end` would have no partner in the table either.
        if self.unpaired.contains(&token.start())
            && body
                .iter()
                .any(|token| matches!(token.name(&self.text), "begin" | "end"))
        {
            self.restore(position);
            return Ok(false);
        }
        self.count_expansion("begin")?;
        if self.is_source(token) {
            self.last_expansion = self.place(token);
        }
        let mut tokens = Vec::new();
        if begins {
            let recording = std::mem::take(&mut self.recording);
            let arguments = self.arguments(&definition.begin.arguments);
            self.recording = recording;
            tokens.push(self.group_marks[0]);
            tokens.extend(substitute(&definition.begin.body, &arguments?));
            self.part_from_word(&mut tokens);
        } else {
            tokens.extend(definition.end.iter().map(|token| token.lowered()));
            tokens.push(self.group_marks[1]);
        }
        self.insert(tokens, Some(used_at))?;
        Ok(true)
    }

    fn arguments(&mut self, arguments: &Arguments) -> Parsed<Vec<Vec<Token>>> {
        let mut values = Vec::new();
        match arguments {
            Arguments::Count(count, default) => {
                if let Some(default) = default {
                    let given = self.raw_option()?;
                    values.push(given.unwrap_or_else(|| default.clone()));
                }
                while values.len() < *count {
                    values.push(self.raw_argument()?);
                }
            }
            Arguments::Document(arguments) => {
                for argument in arguments {
                    let value = match argument {
                        Argument::Mandatory => self.raw_argument()?,
                        Argument::Optional(default) => match self.raw_option()? {
                            Some(value) => value,
                            None => match default {
                                Some(default) => default.clone(),
                                None => self.synthesize("\\NoValue "),
                            },
                        },
                        Argument::Star => {
                            let found = self
                                .peek_raw()
                                .is_some_and(|token| token.is(&self.text, '*'));
                            if found {
                                self.input.next();
                            }
                            self.synthesize(if found {
                                "\\BooleanTrue"
                            } else {
                                "\\BooleanFalse"
                            })
                        }
                    };
                    values.push(value);
                }
            }
            Arguments::Pattern(pattern) => {
                for (index, expected) in pattern.iter().enumerate() {
                    if !matches!(expected.kind, Kind::Parameter(_)) {
                        self.match_literal(*expected)?;
                        continue;
                    }
                    let delimiter = pattern
                        .get(index + 1)
                        .filter(|token| !matches!(token.kind, Kind::Parameter(_)));
                    values.push(match delimiter {
                        None => self.raw_argument()?,
                        Some(delimiter) => self.delimited(*delimiter)?,
                    });
                }
            }
        }
        Ok(values)
    }

    fn matches_literal(&self, token: Token, expected: Token) -> bool {
        let text = |token: Token| token.text(&self.text);
        token.kind == expected.kind
            && (token.kind == Kind::Space || text(token).trim_end() == text(expected).trim_end())
    }

    fn match_literal(&mut self, expected: Token) -> Parsed<()> {
        match self.peek_raw() {
            Some(token) if self.matches_literal(token, expected) => {
                self.next_raw()?;
                Ok(())
            }
            _ => self.unexpected(),
        }
    }

    /// Tokens up to, and not including, a delimiter outside braces.
    fn delimited(&mut self, delimiter: Token) -> Parsed<Vec<Token>> {
        let mut depth = 0usize;
        let mut tokens = Vec::new();
        loop {
            let Some(token) = self.peek_raw() else {
                return self.unexpected();
            };
            if depth == 0 && self.matches_literal(token, delimiter) {
                let grouped = tokens
                    .first()
                    .is_some_and(|t: &Token| t.is(&self.text, '{'))
                    && tokens.last().is_some_and(|t| t.is(&self.text, '}'));
                if grouped {
                    tokens.pop();
                    tokens.remove(0);
                }
                return Ok(tokens);
            }
            if token.is(&self.text, '{') {
                depth += 1;
            } else if token.is(&self.text, '}') {
                depth = depth.saturating_sub(1);
            }
            self.next_raw()?;
            tokens.push(token);
        }
    }

    pub(super) fn skip_raw_spaces(&mut self) -> Parsed<()> {
        while self
            .peek_raw()
            .is_some_and(|token| matches!(token.kind, Kind::Space | Kind::Newline | Kind::Comment))
        {
            self.next_raw()?;
        }
        Ok(())
    }

    /// The tokens of a `{...}` group as written, or one token.
    pub(super) fn raw_argument(&mut self) -> Parsed<Vec<Token>> {
        self.skip_raw_spaces()?;
        if !self
            .peek_raw()
            .is_some_and(|token| token.is(&self.text, '{'))
        {
            return Ok(vec![self.single_token()?]);
        }
        self.next_raw()?;
        let mut depth = 0usize;
        let mut tokens = Vec::new();
        loop {
            let Some(token) = self.next_raw()? else {
                return self.unexpected();
            };
            if token.is(&self.text, '{') {
                depth += 1;
            } else if token.is(&self.text, '}') {
                if depth == 0 {
                    return Ok(tokens);
                }
                depth -= 1;
            }
            tokens.push(token);
        }
    }

    /// The tokens of a `[...]` option as written.
    fn raw_option(&mut self) -> Parsed<Option<Vec<Token>>> {
        self.attempt(|parser| {
            parser.skip_raw_spaces()?;
            if !parser
                .peek_raw()
                .is_some_and(|token| token.is(&parser.text, '['))
            {
                return parser.unexpected();
            }
            parser.next_raw()?;
            let mut depth = 0usize;
            let mut tokens = Vec::new();
            loop {
                let Some(token) = parser.next_raw()? else {
                    return parser.unexpected();
                };
                if token.is(&parser.text, '{') {
                    depth += 1;
                } else if token.is(&parser.text, '}') {
                    if depth == 0 {
                        return parser.unexpected();
                    }
                    depth -= 1;
                } else if depth == 0 && token.is(&parser.text, ']') {
                    return Ok(tokens);
                }
                tokens.push(token);
            }
        })
    }

    /// The control sequence being defined, in braces or not.
    fn defined_name(&mut self) -> Parsed<String> {
        self.skip_raw_spaces()?;
        let braced = self
            .peek_raw()
            .is_some_and(|token| token.is(&self.text, '{'));
        if braced {
            self.next_raw()?;
            self.skip_raw_spaces()?;
        }
        let Some(token) = self.peek_raw().filter(|token| token.kind == Kind::Control) else {
            return self.unexpected();
        };
        self.next_raw()?;
        if braced {
            self.skip_raw_spaces()?;
            if !self
                .peek_raw()
                .is_some_and(|token| token.is(&self.text, '}'))
            {
                return self.unexpected();
            }
            self.next_raw()?;
        }
        Ok(self.name(token).to_owned())
    }

    fn accept_star(&mut self) -> Parsed<()> {
        if self
            .peek_raw()
            .is_some_and(|token| token.is(&self.text, '*'))
        {
            self.next_raw()?;
        }
        Ok(())
    }

    fn argument_count(&mut self) -> Parsed<Arguments> {
        let Some(count) = self.raw_option()? else {
            return Ok(Arguments::Count(0, None));
        };
        let count = self.source(&count);
        let count = match count.trim() {
            "" => Some(0),
            count => count.parse().ok().filter(|count| *count <= 9),
        };
        let Some(count) = count else {
            return self.miss("expected at most nine macro arguments");
        };
        let default = if count > 0 { self.raw_option()? } else { None };
        Ok(Arguments::Count(count, default))
    }

    fn document_arguments(&mut self) -> Parsed<Arguments> {
        let specification = self.raw_argument()?;
        let mut arguments = Vec::new();
        let mut tokens = specification.into_iter();
        while let Some(token) = tokens.next() {
            for ch in token.text(&self.text).chars() {
                match ch {
                    'm' => arguments.push(Argument::Mandatory),
                    'o' => arguments.push(Argument::Optional(None)),
                    's' => arguments.push(Argument::Star),
                    'O' => {
                        let default = tokens
                            .by_ref()
                            .skip(1)
                            .take_while(|token| !token.is(&self.text, '}'))
                            .collect();
                        arguments.push(Argument::Optional(Some(default)));
                    }
                    _ => {}
                }
            }
        }
        Ok(Arguments::Document(arguments))
    }

    /// A definition at the front of the input.
    pub(super) fn definition(&mut self) -> Parsed<()> {
        let Some(token) = self.next_raw()? else {
            return self.unexpected();
        };
        let command = self.name(token).to_owned();
        let start = self.place(token);
        match command.as_str() {
            "global" => {
                self.global_definition = true;
                self.skip_raw_spaces()?;
                let next = self.peek_raw().map(|token| self.name(token).to_owned());
                let result = match next {
                    Some(next) if is_definition(&next) => self.definition(),
                    _ => self.unexpected(),
                };
                self.global_definition = false;
                result
            }
            "def" | "gdef" | "edef" | "xdef" => {
                self.global_definition |= matches!(command.as_str(), "gdef" | "xdef");
                let name = self.defined_name()?;
                let mut pattern = Vec::new();
                loop {
                    let Some(token) = self.peek_raw() else {
                        return self.unexpected();
                    };
                    if token.is(&self.text, '{') {
                        break;
                    }
                    self.next_raw()?;
                    pattern.push(token);
                }
                let body = if matches!(command.as_str(), "edef" | "xdef") {
                    self.group_tokens()?
                } else {
                    self.raw_argument()?
                };
                self.define(
                    name,
                    Macro {
                        arguments: Arguments::Pattern(pattern),
                        body,
                    },
                );
                self.global_definition = false;
                Ok(())
            }
            "let" => {
                let name = self.defined_name()?;
                self.skip_raw_spaces()?;
                if self
                    .peek_raw()
                    .is_some_and(|token| token.is(&self.text, '='))
                {
                    self.next_raw()?;
                    self.skip_raw_spaces()?;
                }
                let target = self.single_token()?;
                let known = self.macros.get(self.name(target)).cloned();
                let definition = known.unwrap_or_else(|| {
                    Rc::new(Macro {
                        arguments: Arguments::Count(0, None),
                        body: vec![target],
                    })
                });
                self.define_shared(name, definition);
                Ok(())
            }
            "DeclareMathOperator" => {
                self.accept_star()?;
                let name = self.defined_name()?;
                let mut body = self.synthesize("\\mathop{\\mathrm{");
                body.extend(self.raw_argument()?);
                body.extend(self.synthesize("}}"));
                if !self.reports_known_macro(&name, start) {
                    let arguments = Arguments::Count(0, None);
                    self.define(name, Macro { arguments, body });
                }
                Ok(())
            }
            _ if command.ends_with("environment") => self.environment_definition(&command, start),
            _ => {
                self.accept_star()?;
                let name = self.defined_name()?;
                let arguments = if command.ends_with("DocumentCommand") {
                    self.document_arguments()?
                } else {
                    self.argument_count()?
                };
                let body = self.raw_argument()?;
                let is_kept = match command.as_str() {
                    "newcommand" | "DeclareRobustCommand" | "NewDocumentCommand" => {
                        self.reports_known_macro(&name, start)
                    }
                    "providecommand" | "ProvideDocumentCommand" => self.macros.contains_key(&name),
                    _ => false,
                };
                if !is_kept {
                    self.define(name, Macro { arguments, body });
                }
                Ok(())
            }
        }
    }

    /// Whether a macro exists already. The one defined at `start` then has no
    /// effect, which the user is told.
    fn reports_known_macro(&mut self, name: &str, start: usize) -> bool {
        let is_known = self.macros.contains_key(name);
        if is_known && self.extensions.macros {
            self.mistakes
                .push((start, Mistake::RepeatedDefinition(format!("\\{name}"))));
        }
        is_known
    }

    fn environment_definition(&mut self, command: &str, start: usize) -> Parsed<()> {
        self.accept_star()?;
        let name = self.raw_argument()?;
        let name = self.source(&name).trim().to_owned();
        let arguments = self.argument_count()?;
        let begin = self.raw_argument()?;
        let end = self.raw_argument()?;
        let exists = self.environments.contains_key(&name);
        if command == "newenvironment"
            && let Some(known) = self.environments.get(&name)
            // The same definition can be read again.
            && known.start != start
        {
            self.mistakes
                .push((start, Mistake::RepeatedDefinition(name.clone())));
        }
        if self.extensions.macros && (command == "renewenvironment" || !exists) {
            self.environments.insert(
                name,
                Rc::new(Environment {
                    begin: Macro {
                        arguments,
                        body: begin,
                    },
                    end,
                    start,
                }),
            );
        }
        Ok(())
    }

    fn define(&mut self, name: String, definition: Macro) {
        self.define_shared(name, Rc::new(definition));
    }

    fn define_shared(&mut self, name: String, definition: Rc<Macro>) {
        // Pandoc's own templates define `\pandocbounded`, which the reader knows.
        if !self.extensions.macros || name == "pandocbounded" {
            return;
        }
        let previous = self.macros.insert(name.clone(), definition);
        if self.global_definition {
            self.shadowed.retain(|(shadowed, _)| *shadowed != name);
        } else {
            self.shadowed.push((name, previous));
        }
    }
}

fn substitute(body: &[Token], arguments: &[Vec<Token>]) -> Vec<Token> {
    let mut tokens = Vec::with_capacity(body.len());
    for token in body {
        match token.kind {
            Kind::Parameter(number) => {
                if let Some(value) = arguments.get(usize::from(number) - 1) {
                    tokens.extend_from_slice(value);
                }
            }
            _ => tokens.push(token.lowered()),
        }
    }
    tokens
}
