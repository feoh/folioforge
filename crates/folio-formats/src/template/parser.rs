//! Parser for the template language.

use super::{TemplateError, TemplateFault};
use crate::layout::{self, Doc, Node};

/// Nested conditionals and loops.
const MAX_DEPTH: usize = 128;
/// Partials within partials; Pandoc writes `(loop)` for deeper ones.
const MAX_PARTIAL_DEPTH: usize = 50;
/// Partials that include themselves more than once grow exponentially.
const MAX_PARTIALS: usize = 10_000;
const RESERVED: [&str; 6] = ["else", "endif", "elseif", "endfor", "sep", "it"];

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Part {
    Literal(Doc),
    Interpolate(Variable),
    If(Variable, Vec<Part>, Vec<Part>),
    For(Variable, Vec<Part>, Vec<Part>),
    /// Later lines are indented to the column where the parts begin.
    Nested(Vec<Part>),
    Partial(Vec<Part>, Vec<Pipe>),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Variable {
    pub path: Vec<String>,
    pub pipes: Vec<Pipe>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Pipe {
    Pairs,
    First,
    Last,
    Rest,
    AllButLast,
    Uppercase,
    Lowercase,
    Length,
    Reverse,
    Chomp,
    Nowrap,
    Alpha,
    Roman,
    Block(layout::Justify, usize, String, String),
}

/// Whether the variable is printed, and only with a pipe that keeps its lines
/// from being filled.
pub(super) fn is_unwrapped(parts: &[Part], name: &str) -> bool {
    let unfills = |pipe: &Pipe| matches!(pipe, Pipe::Nowrap | Pipe::Reverse);
    always_has_pipe(parts, name, &unfills)
}

/// Whether the variable is printed, and only with the pipe `reverse`.
pub(super) fn is_reversed(parts: &[Part], name: &str) -> bool {
    always_has_pipe(parts, name, &|pipe| *pipe == Pipe::Reverse)
}

fn always_has_pipe(parts: &[Part], name: &str, wanted: &dyn Fn(&Pipe) -> bool) -> bool {
    fn collect(parts: &[Part], name: &str, wanted: &dyn Fn(&Pipe) -> bool, found: &mut Vec<bool>) {
        for part in parts {
            match part {
                Part::Interpolate(variable) => {
                    if variable.path == [name] {
                        found.push(variable.pipes.iter().any(wanted));
                    }
                }
                Part::If(_, first, second) | Part::For(_, first, second) => {
                    collect(first, name, wanted, found);
                    collect(second, name, wanted, found);
                }
                Part::Nested(parts) | Part::Partial(parts, _) => {
                    collect(parts, name, wanted, found);
                }
                Part::Literal(_) => {}
            }
        }
    }
    let mut found = Vec::new();
    collect(parts, name, wanted, &mut found);
    !found.is_empty() && !found.contains(&false)
}

/// Finds the source of a partial by name.
pub(super) type Loader<'a> = &'a dyn Fn(&str) -> Result<String, TemplateError>;

pub(super) fn parse(source: &str, loader: Loader) -> Result<Vec<Part>, TemplateError> {
    parse_source(source, loader, 0, &mut 0)
}

fn parse_source(
    source: &str,
    loader: Loader,
    partial_depth: usize,
    partials: &mut usize,
) -> Result<Vec<Part>, TemplateError> {
    let source: Vec<char> = source.chars().collect();
    let first_line_end = source
        .iter()
        .position(|ch| matches!(ch, '\n' | '\r'))
        .unwrap_or(source.len());
    let mut parser = Parser {
        source,
        loader,
        partial_depth,
        partials,
        at: Position {
            index: 0,
            column: 1,
        },
        nested: None,
        in_directive: false,
        breaking: false,
        after_spaces: 0,
        first_line_end,
        depth: 0,
    };
    let parts = parser.template()?;
    match parser.peek(0) {
        Some(_) => Err(parser.unexpected()),
        None => Ok(parts),
    }
}

fn syntax_error(message: String) -> TemplateError {
    TemplateError::with_fault(TemplateFault::Syntax, message)
}

#[derive(Clone, Copy)]
struct Position {
    index: usize,
    /// Counted from one.
    column: usize,
}

struct Parser<'a> {
    source: Vec<char>,
    loader: Loader<'a>,
    partial_depth: usize,
    partials: &'a mut usize,
    at: Position,
    /// Column of the innermost open `$^$`.
    nested: Option<usize>,
    in_directive: bool,
    /// Whether spaces are breakable, as between two `$~$`.
    breaking: bool,
    /// Where the last text of nothing but spaces on the first line ended.
    after_spaces: usize,
    first_line_end: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.source.get(self.at.index + ahead).copied()
    }

    fn looking_at(&self, expected: &str) -> bool {
        expected
            .chars()
            .enumerate()
            .all(|(index, ch)| self.peek(index) == Some(ch))
    }

    fn bump(&mut self) {
        match self.peek(0) {
            None => return,
            Some('\n') => self.at.column = 1,
            Some('\t') => self.at.column += 8 - (self.at.column - 1) % 8,
            Some(_) => self.at.column += 1,
        }
        self.at.index += 1;
    }

    fn eat(&mut self, expected: &str) -> bool {
        let found = self.looking_at(expected);
        if found {
            expected.chars().for_each(|_| self.bump());
        }
        found
    }

    fn take_while(&mut self, accept: impl Fn(char) -> bool) -> String {
        let start = self.at.index;
        while self.peek(0).is_some_and(&accept) {
            self.bump();
        }
        self.source[start..self.at.index].iter().collect()
    }

    fn spaces(&mut self) -> String {
        self.take_while(|ch| matches!(ch, ' ' | '\t'))
    }

    fn unexpected(&self) -> TemplateError {
        let line = self.source[..self.at.index]
            .iter()
            .filter(|ch| **ch == '\n')
            .count();
        let found = match self.peek(0) {
            Some(ch) => format!("{ch:?}"),
            None => "end of input".to_owned(),
        };
        syntax_error(format!(
            "unexpected {found} (line {}, column {})",
            line + 1,
            self.at.column
        ))
    }

    /// Run a parser that leaves the position alone when it finds nothing.
    fn attempt<T>(&mut self, parse: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let start = self.at;
        let found = parse(self);
        if found.is_none() {
            self.at = start;
        }
        found
    }

    fn line_end(&mut self) -> bool {
        if self.eat("\r\n") {
            self.at.column = 1;
            return true;
        }
        if self.eat("\r") {
            self.at.column = 1;
            return true;
        }
        self.eat("\n")
    }

    fn at_line_end(&self) -> bool {
        matches!(self.peek(0), None | Some('\n' | '\r'))
    }

    /// A line end inside the current nesting, whose indentation it skips.
    fn nested_line_end(&mut self) -> bool {
        self.attempt(|parser| {
            if !parser.line_end() {
                return None;
            }
            if let Some(column) = parser.nested {
                while parser.at.column < column && matches!(parser.peek(0), Some(' ' | '\t')) {
                    parser.bump();
                }
                if parser.at.column < column && !parser.in_directive {
                    return None;
                }
            }
            Some(())
        })
        .is_some()
    }

    fn skip_rest_of_line(&mut self) -> bool {
        self.attempt(|parser| {
            parser.spaces();
            parser.nested_line_end().then_some(())
        })
        .is_some()
    }

    fn skip_comments(&mut self) {
        while self.looking_at("$--") {
            let whole_line = self.at.column == 1;
            self.take_while(|ch| ch != '\n');
            if whole_line {
                self.line_end();
            }
        }
    }

    fn template(&mut self) -> Result<Vec<Part>, TemplateError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(TemplateError::new("template nesting limit exceeded"));
        }
        let mut parts = Vec::new();
        loop {
            self.skip_comments();
            let part = match self.peek(0) {
                None => break,
                Some('$') => match self.directive()? {
                    Some(part) => part,
                    None => break,
                },
                Some('\n' | '\r') => {
                    if !self.nested_line_end() {
                        break;
                    }
                    let indentation = self.spaces();
                    match self.breaking {
                        true => Part::Literal(layout::space()),
                        false => Part::Literal(layout::text(&format!("\n{indentation}"))),
                    }
                }
                Some(_) => {
                    let text = self.take_while(|ch| !matches!(ch, '$' | '\n' | '\r'));
                    if self.at.index <= self.first_line_end
                        && text.trim_matches([' ', '\t']).is_empty()
                    {
                        self.after_spaces = self.at.index;
                    }
                    Part::Literal(self.literal(&text))
                }
            };
            parts.push(part);
        }
        self.depth -= 1;
        Ok(parts)
    }

    fn literal(&self, text: &str) -> Doc {
        if !self.breaking {
            return layout::text(text);
        }
        let mut doc = Doc::default();
        for (index, word) in text.split([' ', '\t']).enumerate() {
            if index > 0 {
                doc.push(Node::Space);
            }
            if !word.is_empty() {
                doc.push(word);
            }
        }
        doc
    }

    /// What closes a directive that is opened here.
    fn open(&mut self) -> Option<&'static str> {
        let closer = if self.eat("${") {
            "}"
        } else if self.eat("$") {
            "$"
        } else {
            return None;
        };
        self.spaces();
        Some(closer)
    }

    fn close(&mut self, closer: &str) -> Option<()> {
        self.spaces();
        self.eat(closer).then_some(())
    }

    fn keyword(&mut self, keyword: &str) -> bool {
        self.attempt(|parser| {
            let closer = parser.open()?;
            parser.eat(keyword).then_some(())?;
            parser.close(closer)
        })
        .is_some()
    }

    fn keyword_with_variable(&mut self, keyword: &str) -> Result<Option<Variable>, TemplateError> {
        let start = self.at;
        let Some(closer) = self.open() else {
            return Ok(None);
        };
        if !(self.eat(keyword) && self.eat("(")) {
            self.at = start;
            return Ok(None);
        }
        self.spaces();
        let variable = self.variable()?.ok_or_else(|| self.unexpected())?;
        self.spaces();
        if !self.eat(")") || self.close(closer).is_none() {
            return Err(self.unexpected());
        }
        Ok(Some(variable))
    }

    /// `None` at a directive that ends the enclosing template.
    fn directive(&mut self) -> Result<Option<Part>, TemplateError> {
        let start = self.at;
        if let Some(condition) = self.keyword_with_variable("if")? {
            return self
                .in_directive(|parser| parser.conditional(condition))
                .map(Some);
        }
        if let Some(variable) = self.keyword_with_variable("for")? {
            return self
                .in_directive(|parser| parser.repeat(variable))
                .map(Some);
        }
        if self.keyword("~") {
            self.breaking = !self.breaking;
            return Ok(Some(Part::Literal(Doc::default())));
        }
        if self.keyword("^") {
            return self.nested_parts(start.column).map(Some);
        }
        if self.eat("$$") {
            return Ok(Some(Part::Literal("$".into())));
        }
        if ["else", "endif", "endfor", "sep"]
            .iter()
            .any(|end| self.at_keyword(end))
            || self.at_keyword("elseif")
        {
            return Ok(None);
        }
        let closer = self.open().ok_or_else(|| self.unexpected())?;
        if let Some(name) = self.partial_name() {
            let part = self.partial(&name)?;
            self.close(closer).ok_or_else(|| self.unexpected())?;
            return Ok(Some(self.place(start, part, true)));
        }
        let variable = self.variable()?.ok_or_else(|| self.unexpected())?;
        let part = if self.eat(":") {
            let name = self.partial_name().ok_or_else(|| self.unexpected())?;
            let mut separator = Vec::new();
            let part = self.partial_with(&name, &mut separator)?;
            Part::For(variable, vec![part], separator)
        } else if self.peek(0) == Some('[') {
            let separator = self.separator()?;
            let it = Variable {
                path: vec!["it".to_owned()],
                pipes: Vec::new(),
            };
            Part::For(variable, vec![Part::Interpolate(it)], separator)
        } else {
            Part::Interpolate(variable)
        };
        self.close(closer).ok_or_else(|| self.unexpected())?;
        Ok(Some(self.place(start, part, false)))
    }

    fn at_keyword(&mut self, keyword: &str) -> bool {
        let start = self.at;
        let found = self.open().is_some()
            && self.eat(keyword)
            && !self
                .peek(0)
                .is_some_and(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/'));
        self.at = start;
        found
    }

    fn in_directive<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<T, TemplateError>,
    ) -> Result<T, TemplateError> {
        let outer = std::mem::replace(&mut self.in_directive, true);
        let result = parse(self);
        self.in_directive = outer;
        result
    }

    /// A line end after `$if(…)$` is dropped, and then so is the one after
    /// `$endif$`.
    fn conditional(&mut self, condition: Variable) -> Result<Part, TemplateError> {
        let multiline = self.skip_rest_of_line();
        let part = self.branches(condition, multiline)?;
        if !self.keyword("endif") {
            return Err(self.unexpected());
        }
        if multiline {
            self.skip_rest_of_line();
        }
        Ok(part)
    }

    fn branches(&mut self, condition: Variable, multiline: bool) -> Result<Part, TemplateError> {
        let then = self.template()?;
        let mut otherwise = Vec::new();
        if self.keyword("else") {
            if multiline {
                self.skip_rest_of_line();
            }
            otherwise = self.template()?;
        } else if let Some(condition) = self.keyword_with_variable("elseif")? {
            self.depth += 1;
            let multiline = self.skip_rest_of_line();
            otherwise = vec![self.branches(condition, multiline)?];
            self.depth -= 1;
        }
        Ok(Part::If(condition, then, otherwise))
    }

    fn repeat(&mut self, variable: Variable) -> Result<Part, TemplateError> {
        let multiline = self.skip_rest_of_line();
        let body = self.template()?;
        let mut separator = Vec::new();
        if self.keyword("sep") {
            if multiline {
                self.skip_rest_of_line();
            }
            separator = self.template()?;
        }
        if !self.keyword("endfor") {
            return Err(self.unexpected());
        }
        if multiline {
            self.skip_rest_of_line();
        }
        Ok(Part::For(variable, body, separator))
    }

    fn nested_parts(&mut self, column: usize) -> Result<Part, TemplateError> {
        let outer = self.nested.replace(column);
        let mut parts = self.template()?;
        // Blank lines do not end the nesting by themselves.
        loop {
            let start = self.at;
            let mut blank_lines = 0;
            while self
                .attempt(|parser| (parser.line_end() && parser.at_line_end()).then_some(()))
                .is_some()
                && self.peek(0).is_some()
            {
                blank_lines += 1;
            }
            let mut more = Vec::new();
            if blank_lines > 0
                && self
                    .attempt(|p| p.nested_line_end().then_some(()))
                    .is_some()
            {
                more.push(Part::Literal(layout::text(&"\n".repeat(blank_lines + 1))));
                more.extend(self.template()?);
            }
            if more.is_empty() {
                self.at = start;
                break;
            }
            parts.extend(more);
        }
        self.nested = outer;
        Ok(Part::Nested(parts))
    }

    /// A value alone on its line keeps the indentation of that line. On the
    /// first line, a value at the end keeps its column if only spaces separate
    /// it from another directive.
    fn place(&mut self, start: Position, part: Part, drop_line_end: bool) -> Part {
        let begins_line = start.index == self.after_spaces
            || self.source[..start.index]
                .iter()
                .rev()
                .take_while(|ch| !matches!(ch, '\n' | '\r'))
                .all(|ch| matches!(ch, ' ' | '\t'));
        let alone = begins_line && self.at_line_end();
        if begins_line && drop_line_end {
            self.skip_rest_of_line();
        }
        if alone && start.column != 1 && Some(start.column) != self.nested {
            Part::Nested(vec![part])
        } else {
            part
        }
    }

    fn identifier(&mut self) -> Option<String> {
        self.peek(0).filter(|ch| ch.is_alphabetic())?;
        Some(self.take_while(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-')))
    }

    fn variable(&mut self) -> Result<Option<Variable>, TemplateError> {
        let start = self.at;
        let mut path = Vec::new();
        loop {
            match self.identifier() {
                Some(name)
                    if !RESERVED.contains(&name.as_str()) || name == "it" && path.is_empty() =>
                {
                    path.push(name);
                }
                _ if path.is_empty() => {
                    self.at = start;
                    return Ok(None);
                }
                _ => return Err(self.unexpected()),
            }
            if !self.eat(".") {
                break;
            }
        }
        let pipes = self.pipes()?;
        Ok(Some(Variable { path, pipes }))
    }

    fn pipes(&mut self) -> Result<Vec<Pipe>, TemplateError> {
        let mut pipes = Vec::new();
        while self.eat("/") {
            let name = self.take_while(char::is_alphabetic);
            pipes.push(match name.as_str() {
                "pairs" => Pipe::Pairs,
                "first" => Pipe::First,
                "last" => Pipe::Last,
                "rest" => Pipe::Rest,
                "allbutlast" => Pipe::AllButLast,
                "uppercase" => Pipe::Uppercase,
                "lowercase" => Pipe::Lowercase,
                "length" => Pipe::Length,
                "reverse" => Pipe::Reverse,
                "chomp" => Pipe::Chomp,
                "nowrap" => Pipe::Nowrap,
                "alpha" => Pipe::Alpha,
                "roman" => Pipe::Roman,
                "left" => self.block_pipe(layout::Justify::Left)?,
                "right" => self.block_pipe(layout::Justify::Right)?,
                "center" => self.block_pipe(layout::Justify::Center)?,
                _ => return Err(syntax_error(format!("unknown pipe {name}"))),
            });
        }
        Ok(pipes)
    }

    fn block_pipe(&mut self, justify: layout::Justify) -> Result<Pipe, TemplateError> {
        const MAX_BLOCK_WIDTH: usize = 10_000;
        self.spaces();
        let digits = self.take_while(|ch| ch.is_ascii_digit());
        let width = digits
            .parse::<usize>()
            .ok()
            .filter(|width| *width <= MAX_BLOCK_WIDTH)
            .ok_or_else(|| self.unexpected())?;
        let left = self.quoted()?;
        let right = self.quoted()?;
        Ok(Pipe::Block(justify, width, left, right))
    }

    /// An optional quoted string after spaces.
    fn quoted(&mut self) -> Result<String, TemplateError> {
        let start = self.at;
        self.spaces();
        if !self.eat("\"") {
            self.at = start;
            return Ok(String::new());
        }
        let mut content = String::new();
        loop {
            match self.peek(0) {
                None => return Err(self.unexpected()),
                Some('"') => break,
                Some('\\') if self.peek(1).is_some() => {
                    self.bump();
                    content.extend(self.peek(0));
                }
                Some(ch) => content.push(ch),
            }
            self.bump();
        }
        self.bump();
        Ok(content)
    }

    /// Text in brackets, repeated between values.
    fn separator(&mut self) -> Result<Vec<Part>, TemplateError> {
        if !self.eat("[") {
            return Ok(Vec::new());
        }
        let separator = self.take_while(|ch| ch != ']');
        if !self.eat("]") {
            return Err(self.unexpected());
        }
        Ok(vec![Part::Literal(layout::text(&separator))])
    }

    fn partial_name(&mut self) -> Option<String> {
        self.attempt(|parser| {
            let name = parser.take_while(|ch| {
                ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | '\\')
            });
            (!name.is_empty() && parser.eat("()")).then_some(name)
        })
    }

    fn partial(&mut self, name: &str) -> Result<Part, TemplateError> {
        self.partial_with(name, &mut Vec::new())
    }

    fn partial_with(
        &mut self,
        name: &str,
        separator: &mut Vec<Part>,
    ) -> Result<Part, TemplateError> {
        *separator = self.separator()?;
        let parts = if self.partial_depth >= MAX_PARTIAL_DEPTH {
            vec![Part::Literal("(loop)".into())]
        } else {
            *self.partials += 1;
            if *self.partials > MAX_PARTIALS {
                return Err(TemplateError::new("too many partials"));
            }
            let source = (self.loader)(name)?;
            let source = source.strip_suffix('\n').unwrap_or(&source);
            parse_source(source, self.loader, self.partial_depth + 1, self.partials).map_err(
                |error| TemplateError::with_fault(error.fault, format!("{name}: {error}")),
            )?
        };
        Ok(Part::Partial(parts, self.pipes()?))
    }
}
