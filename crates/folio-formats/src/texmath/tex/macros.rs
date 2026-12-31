//! Definitions at the start of a formula, replaced in the whole of what follows
//! before that is read as a formula.
//!
//! Pandoc 3.14 puts the body of a command in braces, which shows: two bars from
//! two macros form no pair, and a mistake stands where it is in the new text.
//! The rules were measured from the output of the program.
use super::{MAX_SOURCE_BYTES, after_space};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};

/// The characters that all replacements together may read and write: so many for
/// each of the formula and some more, since a document can have many formulas.
const WORK_PER_CHARACTER: usize = 64;
const LEAST_WORK: usize = 4 * 1024;
const MAX_WORK: usize = 4 * MAX_SOURCE_BYTES;
/// A name with other characters than letters is no longer than this.
const MAX_NAME: usize = 40;

/// The arguments of a macro and where they end.
type Arguments = (Vec<Vec<char>>, usize);

struct Definition {
    parameters: usize,
    /// What the first parameter is without an optional argument.
    default: Option<Vec<char>>,
    body: Vec<char>,
    /// What an environment ends with.
    end: Option<Vec<char>>,
    /// Whether the replacement stands in braces.
    is_braced: bool,
}

#[derive(Default)]
struct Definitions {
    commands: HashMap<String, Definition>,
    environments: HashMap<String, Definition>,
    /// The letters of each name that goes on after them, such as `\a1`.
    long_names: HashSet<String>,
}

/// The formula with every macro replaced, or `None` if it does not start with a
/// definition.
pub(super) fn replaced(source: &[char]) -> Option<Vec<char>> {
    let mut definitions = Definitions::default();
    let mut start = 0;
    while let Some(end) = definitions.read(source, after_comments(source, start)) {
        start = end;
    }
    if start == 0 {
        return None;
    }
    let rest = &source[after_comments(source, start)..];
    let replacement = Replacement {
        definitions: &definitions,
        rest: rest.iter().rev().copied().collect(),
        output: Vec::new(),
        open: Vec::new(),
        work: Cell::new(0),
        max_work: (WORK_PER_CHARACTER * source.len() + LEAST_WORK).min(MAX_WORK),
    };
    // A macro without an end stays as it is.
    Some(replacement.run().unwrap_or_else(|| rest.to_vec()))
}

/// The place after any space and closed comments at `index`.
fn after_comments(source: &[char], mut index: usize) -> usize {
    loop {
        index = after_space(source, index);
        if source.get(index) != Some(&'%') {
            return index;
        }
        let rest = &source[index..];
        let Some(end) = rest.iter().position(|character| *character == '\n') else {
            return index;
        };
        index += end + 1;
    }
}

/// How many characters a command at the start takes, its backslash included.
fn command_length(source: impl Iterator<Item = char>) -> usize {
    let mut source = source.skip(1).peekable();
    if source.peek().is_some_and(char::is_ascii_alphabetic) {
        1 + source.take_while(char::is_ascii_alphabetic).count()
    } else {
        1 + usize::from(source.peek().is_some())
    }
}

/// The content of the braces at `index` without its comments, and its end.
fn braced(source: &[char], index: usize) -> Option<(Vec<char>, usize)> {
    if source.get(index) != Some(&'{') {
        return None;
    }
    let mut content = Vec::new();
    let mut depth = 1usize;
    let mut index = index + 1;
    loop {
        let character = *source.get(index)?;
        match character {
            // Pandoc takes this for a comment and loses what follows it.
            '\\' if source.get(index + 1) == Some(&'%') => return None,
            '\\' => {
                content.push('\\');
                index += 1;
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((content, index + 1));
                }
            }
            '%' => {
                let rest = &source[index..];
                index += rest.iter().position(|character| *character == '\n')? + 1;
                continue;
            }
            _ => {}
        }
        content.push(*source.get(index)?);
        index += 1;
    }
}

impl Definitions {
    /// Read the definition at `start` and tell where it ends.
    fn read(&mut self, source: &[char], start: usize) -> Option<usize> {
        if source.get(start) != Some(&'\\') {
            return None;
        }
        let length = command_length(source[start..].iter().copied());
        let word: String = source[start + 1..start + length].iter().collect();
        let mut index = after_comments(source, start + length);
        let has_star = source.get(index) == Some(&'*');
        if has_star {
            index = after_comments(source, index + 1);
        }
        match word.as_str() {
            "newcommand" | "renewcommand" | "providecommand" => {
                let (name, end) = self.name(source, index)?;
                let (parameters, default, end) = parameters(source, end)?;
                let (body, end) = body(source, end)?;
                let definition = Definition {
                    parameters,
                    default,
                    body,
                    end: None,
                    is_braced: true,
                };
                self.commands.insert(name, definition);
                Some(end)
            }
            "DeclareMathOperator" => {
                let (name, end) = self.name(source, index)?;
                let (words, end) = body(source, after_comments(source, end))?;
                let command = if has_star {
                    r"\operatorname*{"
                } else {
                    r"\operatorname{"
                };
                let definition = Definition {
                    parameters: 0,
                    default: None,
                    body: command.chars().chain(words).chain(['}']).collect(),
                    end: None,
                    is_braced: false,
                };
                self.commands.insert(name, definition);
                Some(end)
            }
            "newenvironment" | "renewenvironment" => {
                let (name, end) = braced(source, index)?;
                let (parameters, default, end) = parameters(source, end)?;
                let (body, end) = braced(source, end)?;
                let (last, end) = braced(source, after_comments(source, end))?;
                let definition = Definition {
                    parameters,
                    default,
                    body,
                    end: Some(last),
                    is_braced: false,
                };
                self.environments
                    .insert(name.into_iter().collect(), definition);
                Some(end)
            }
            _ => None,
        }
    }

    /// The name of a new command, in braces or without, and its end.
    fn name(&mut self, source: &[char], index: usize) -> Option<(String, usize)> {
        let is_braced = source.get(index) == Some(&'{');
        let start = index + usize::from(is_braced);
        if source.get(start) != Some(&'\\') || matches!(source.get(start + 1), None | Some('\\')) {
            return None;
        }
        let mut end = start + command_length(source[start..].iter().copied());
        if is_braced {
            let is_word = source[start + 1].is_ascii_alphabetic();
            let rest = &source[end..];
            let more = rest.iter().take(MAX_NAME).position(|next| *next == '}')?;
            if more > 0 && (!is_word || rest[..more].iter().any(|next| next.is_whitespace())) {
                return None;
            }
            if more > 0 {
                let letters = source[start + 1..end].iter().collect();
                self.long_names.insert(letters);
            }
            end += more;
        }
        let name = source[start + 1..end].iter().collect();
        Some((name, end + usize::from(is_braced)))
    }
}

/// The number of parameters, the default of the first and where they end.
fn parameters(source: &[char], index: usize) -> Option<(usize, Option<Vec<char>>, usize)> {
    let index = after_comments(source, index);
    if source.get(index) != Some(&'[') {
        return Some((0, None, index));
    }
    let digit = after_space(source, index + 1);
    let count = source.get(digit)?.to_digit(10)? as usize;
    let close = after_space(source, digit + 1);
    if source.get(close) != Some(&']') {
        return None;
    }
    let index = after_comments(source, close + 1);
    if count == 0 || source.get(index) != Some(&'[') {
        return Some((count, None, index));
    }
    let rest = &source[index + 1..];
    let length = rest.iter().position(|character| *character == ']')?;
    let end = after_comments(source, index + length + 2);
    Some((count, Some(rest[..length].to_vec()), end))
}

/// The body of a macro: braces, or one command without them.
fn body(source: &[char], index: usize) -> Option<(Vec<char>, usize)> {
    if source.get(index) == Some(&'\\') {
        let end = index + command_length(source[index..].iter().copied());
        return Some((source[index..end].to_vec(), end));
    }
    braced(source, index)
}

struct Replacement<'a> {
    definitions: &'a Definitions,
    /// What is still to be read, from its end.
    rest: Vec<char>,
    output: Vec<char>,
    /// The environments that are open, with their arguments.
    open: Vec<(String, Vec<Vec<char>>)>,
    /// The characters read and copied. Each is counted before that happens, and
    /// at the limit [`Self::peek`] and [`Self::text`] find nothing more.
    work: Cell<usize>,
    max_work: usize,
}

impl Replacement<'_> {
    fn run(mut self) -> Option<Vec<char>> {
        while let Some(character) = self.rest.last().copied() {
            if self.is_exhausted() || self.output.len() > MAX_SOURCE_BYTES {
                return None;
            }
            match character {
                '%' => {
                    let line = self.rest.iter().rev();
                    let length = line.take_while(|character| **character != '\n').count();
                    // The last line stays, and so does a comment before nothing.
                    if self.rest.len() <= length + 1 {
                        self.output.extend(self.rest.drain(..).rev());
                    } else {
                        self.rest.truncate(self.rest.len() - length - 1);
                    }
                }
                '\\' => self.command(),
                _ => {
                    self.output.push(character);
                    self.rest.pop();
                }
            }
        }
        // At the limit something can have been left out.
        (self.open.is_empty() && !self.is_exhausted()).then_some(self.output)
    }

    /// Count characters before they are read or copied, and tell whether that is
    /// still allowed.
    fn count(&self, characters: usize) -> bool {
        self.work.set(self.work.get().saturating_add(characters));
        !self.is_exhausted()
    }

    fn is_exhausted(&self) -> bool {
        self.work.get() > self.max_work
    }

    /// The character `offset` places further on.
    fn peek(&self, offset: usize) -> Option<char> {
        let index = self.rest.len().checked_sub(offset + 1)?;
        if !self.count(1) {
            return None;
        }
        Some(self.rest[index])
    }

    fn after_space(&self, mut offset: usize) -> usize {
        while self.peek(offset).is_some_and(char::is_whitespace) {
            offset += 1;
        }
        offset
    }

    /// The same as [`after_comments`], in what is still to be read.
    fn after_comments(&self, offset: usize) -> usize {
        let mut index = self.after_space(offset);
        while self.peek(index) == Some('%') {
            let mut end = index;
            while let Some(character) = self.peek(end)
                && character != '\n'
            {
                end += 1;
            }
            if self.peek(end).is_none() {
                break;
            }
            index = self.after_space(end + 1);
        }
        index
    }

    /// The characters from one place to another.
    fn text(&self, start: usize, end: usize) -> impl Iterator<Item = char> {
        let start = if self.count(end - start) { start } else { end };
        let length = self.rest.len();
        self.rest[length - end..length - start]
            .iter()
            .rev()
            .copied()
    }

    /// How many characters the command at `offset` takes.
    fn command_length(&self, offset: usize) -> usize {
        command_length((offset..).map_while(|offset| self.peek(offset)))
    }

    fn command(&mut self) {
        let length = self.command_length(0);
        let mut name: String = self.text(1, length).collect();
        let mut end = length;
        let definitions = self.definitions;
        if matches!(name.as_str(), "begin" | "end")
            && !definitions.environments.is_empty()
            && self.environment(name == "begin", length)
        {
            return;
        }
        if definitions.long_names.contains(&name) {
            let mut long = name.clone();
            for offset in length..length + MAX_NAME {
                let Some(next) = self.peek(offset) else { break };
                long.push(next);
                if definitions.commands.contains_key(&long) {
                    (name, end) = (long.clone(), offset + 1);
                }
            }
        }
        if let Some(definition) = definitions.commands.get(&name) {
            let start = self.after_space(end);
            if let Some((arguments, end)) = self.arguments(definition, start) {
                self.rest.truncate(self.rest.len() - end);
                self.insert(&definition.body, &arguments, definition.is_braced);
                return;
            }
        }
        self.output.extend(self.rest.iter().rev().take(length));
        self.rest.truncate(self.rest.len() - length);
    }

    /// Replace the start or the end of an environment, if it is a new one.
    fn environment(&mut self, is_start: bool, length: usize) -> bool {
        let definitions = self.definitions;
        let start = self.after_comments(length);
        if self.peek(start) != Some('{') {
            return false;
        }
        let mut end = start + 1;
        while let Some(character) = self.peek(end)
            && character != '}'
        {
            end += 1;
        }
        if self.peek(end).is_none() {
            return false;
        }
        let name: String = self.text(start + 1, end).collect();
        let Some(definition) = definitions.environments.get(&name) else {
            return false;
        };
        if is_start {
            let Some((arguments, end)) = self.arguments(definition, end + 1) else {
                return false;
            };
            self.rest.truncate(self.rest.len() - end);
            self.insert(&definition.body, &arguments, false);
            self.open.push((name, arguments));
        } else {
            let Some((_, arguments)) = self.open.pop_if(|(open, _)| *open == name) else {
                return false;
            };
            self.rest.truncate(self.rest.len() - end - 1);
            let last = definition.end.as_deref().unwrap_or_default();
            self.insert(last, &arguments, false);
        }
        true
    }

    /// The arguments of a macro and where they end, or nothing if one is missing
    /// at the end of the formula.
    fn arguments(&self, definition: &Definition, start: usize) -> Option<Arguments> {
        let mut arguments = Vec::new();
        let mut end = start;
        if let Some(default) = &definition.default {
            let open = self.after_comments(end);
            let mut close = open;
            if self.peek(open) == Some('[') {
                while self.peek(close).is_some_and(|character| character != ']') {
                    close += 1;
                }
            }
            if close > open && self.peek(close).is_some() {
                arguments.push(self.text(open + 1, close).collect());
                end = close + 1;
            } else {
                if !self.count(default.len()) {
                    return None;
                }
                arguments.push(default.clone());
            }
        }
        while arguments.len() < definition.parameters {
            let first = self.after_comments(end);
            let (from, to) = match self.peek(first)? {
                // The group around the macro ends before its argument.
                '}' => {
                    arguments.push(Vec::new());
                    end = first;
                    continue;
                }
                '{' => match self.closing_brace(first) {
                    Some(close) => {
                        end = close + 1;
                        (first + 1, close)
                    }
                    None => {
                        end = first + 1;
                        (first, end)
                    }
                },
                '\\' => {
                    end = first + self.command_length(first);
                    (first, end)
                }
                _ => {
                    end = first + 1;
                    (first, end)
                }
            };
            arguments.push(self.text(from, to).collect());
        }
        Some((arguments, end))
    }

    /// The brace that closes the one at `open`, if there is any.
    fn closing_brace(&self, open: usize) -> Option<usize> {
        let mut depth = 0usize;
        let mut index = open;
        while let Some(character) = self.peek(index) {
            match character {
                '\\' => index += 1,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(index);
                    }
                }
                '%' => {
                    while self.peek(index + 1).is_some() && self.peek(index) != Some('\n') {
                        index += 1;
                    }
                }
                _ => {}
            }
            index += 1;
        }
        None
    }

    /// Put a body with its arguments before what is still to be read.
    fn insert(&mut self, body: &[char], arguments: &[Vec<char>], is_braced: bool) {
        if !self.count(body.len()) {
            return;
        }
        let mut text = Vec::new();
        if is_braced {
            text.push('{');
        }
        let mut characters = body.iter().copied().peekable();
        while let Some(character) = characters.next() {
            let argument = (character == '#')
                .then(|| characters.peek()?.to_digit(10)?.checked_sub(1))
                .flatten()
                .and_then(|index| arguments.get(index as usize));
            if let Some(argument) = argument {
                characters.next();
                if !self.count(argument.len()) {
                    return;
                }
                text.extend(argument);
                continue;
            }
            text.push(character);
            if character == '\\' {
                text.extend(characters.next());
            }
        }
        if is_braced {
            text.push('}');
        }
        // Each of them is read again.
        if !self.count(text.len()) {
            return;
        }
        self.rest.extend(text.into_iter().rev());
    }
}

#[cfg(test)]
mod tests {
    use super::{Definitions, Replacement, replaced};
    use crate::linear_time::assert_linear;
    use std::cell::Cell;
    use std::time::Duration;

    fn expand(source: &str) -> Option<String> {
        let source: Vec<char> = source.chars().collect();
        replaced(&source).map(|text| text.into_iter().collect())
    }

    /// The places of the mistakes that Pandoc 3.14 reports show these texts.
    #[test]
    fn a_macro_is_replaced_by_its_body_in_braces() {
        for (source, expected) in [
            (r"\newcommand{\a}{x}\a \foo", r"{x}\foo"),
            (r"\newcommand\a{x} \a b", "{x}b"),
            (r"\newcommand*{\a}{x}{\a }b", "{{x}}b"),
            (r"\newcommand{\a}\alpha\a b", r"{\alpha}b"),
            (r"\newcommand{\a1}{x}\a1\a", r"{x}\a"),
            (r"\newcommand{\a}[1]{x#1}\a b c", "{xb} c"),
            (r"\newcommand{\a}[1]{x#1}{\a }b", "{{x}}b"),
            (r"\newcommand{\a}[1]{#1y}\a\alpha\b", r"{\alphay}\b"),
            (r"\newcommand{\a}[2]{#2#1\#1}\a{b}c", r"{cb\#1}"),
            (r"\newcommand{\a}[2][z]{x#1#2}\a[q]{c}\a d", "{xqc}{xzd}"),
            ("\\newcommand{\\a}{x% }\ny}\\a%b\nc", "{xy}c"),
            (r"\newcommand{\a}{x}\\a\%\ab", r"\\a\%\ab"),
            (r"\newcommand{\a}{\b}\newcommand{\b}{y}\a", "{{y}}"),
            (r"\DeclareMathOperator{\a}{xy}\a z", r"\operatorname{xy}z"),
            (r"\DeclareMathOperator*{\a}{xy}\a", r"\operatorname*{xy}"),
            (
                r"\newenvironment{e}[1]{x#1}{y#1}\begin{e}{q} z\end{e}",
                "xq zyq",
            ),
            // These have no end, or no argument, or are not defined at the start.
            (r"\newcommand{\a}{x\a}\a", r"\a"),
            (r"\newcommand{\a}[1]{x#1}b\a", r"b\a"),
            (
                r"\newcommand{\a}{x}b\newcommand{\b}{y}\b",
                r"b\newcommand{\b}{y}\b",
            ),
            (r"\newenvironment{e}{x}{y}\begin{e}z", r"\begin{e}z"),
        ] {
            assert_eq!(expand(source).as_deref(), Some(expected), "{source}");
        }
        for source in ["x", r"b\newcommand{\a}{x}\a", r"\newcommand{\a}{5\%}\a"] {
            assert_eq!(expand(source), None, "{source}");
        }
    }

    /// The sizes are such that a text that is built in full fits into memory.
    #[test]
    fn a_long_argument_is_not_copied_beyond_the_limit() {
        let definitions = Definitions::default();
        let mut replacement = Replacement {
            definitions: &definitions,
            rest: Vec::new(),
            output: Vec::new(),
            open: Vec::new(),
            work: Cell::new(0),
            max_work: 20_000,
        };
        let body: Vec<char> = "#1".repeat(2_000).chars().collect();
        replacement.insert(&body, &[vec!['x'; 5_000]], false);
        assert!(replacement.rest.len() <= 20_000);
        // Nothing that was cut is taken for the result.
        assert_eq!(replacement.run(), None);
        let source = format!(
            r"\newenvironment{{e}}[1]{{{}}}{{}}\begin{{e}}{{{}}}\end{{e}}",
            "#1".repeat(2_000),
            "x".repeat(5_000)
        );
        let kept = expand(&source).unwrap();
        assert!(kept.starts_with(r"\begin{e}{xxx") && kept.ends_with(r"x}\end{e}"));
    }

    #[test]
    fn a_name_with_a_digit_leaves_the_limit_to_the_rest() {
        let source = format!(
            r"\newcommand{{\v1}}{{{}}}{}",
            r"\alpha ".repeat(100),
            r"\v1 ".repeat(20)
        );
        assert!(!expand(&source).unwrap().contains(r"\v1"));
    }

    /// A document can have many short formulas, so that each of them must not
    /// take the time of a long one.
    #[test]
    fn a_short_formula_takes_little_work() {
        for source in [
            r"\newcommand{\a}{\a\a}\a",
            r"\newcommand{\a}[1]{\a{#1#1}}\a x",
            r"\newenvironment{e}{\begin{e}}{x}\begin{e}",
        ] {
            let start = std::time::Instant::now();
            for _ in 0..1_000 {
                assert!(expand(source).is_some());
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{source}");
        }
        let doubled = format!(
            r"\newcommand{{\a}}[1]{{#1#1}}{}x{}",
            r"\a{".repeat(40),
            "}".repeat(40)
        );
        assert!(expand(&doubled).unwrap().len() < 100_000);
    }

    #[test]
    fn replacing_macros_takes_linear_time() {
        type Shape = (&'static str, fn(usize) -> String);
        let shapes: [Shape; 14] = [
            ("definitions", |size| {
                r"\newcommand{\a}{x}".repeat(size) + &r"\a ".repeat(size)
            }),
            ("a macro in itself", |size| {
                r"\newcommand{\a}{\a\a}".to_owned() + &r"\a ".repeat(size)
            }),
            ("a doubling", |size| {
                r"\newcommand{\a}[1]{#1#1}".to_owned() + &r"\a{".repeat(size) + &"}".repeat(size)
            }),
            ("open braces", |size| {
                r"\newcommand{\a}[2]{x}".to_owned() + &r"\a{".repeat(size)
            }),
            ("open brackets", |size| {
                r"\newcommand{\a}[1][z]{x}".to_owned() + &r"\a[".repeat(size)
            }),
            ("open environments", |size| {
                r"\newenvironment{e}{x}{y}".to_owned() + &r"\begin{e}".repeat(size)
            }),
            ("names without an end", |size| {
                r"\newenvironment{e}{x}{y}".to_owned() + &r"\begin{".repeat(size)
            }),
            ("long names", |size| {
                r"\newcommand{\a1}{x}".to_owned() + &r"\a".repeat(size)
            }),
            ("a long default", |size| {
                r"\newenvironment{e}[1][".to_owned()
                    + &"z".repeat(size)
                    + r"]{\begin{e}}{}\begin{e}"
            }),
            ("a long default of a command", |size| {
                r"\newcommand{\a}[1][".to_owned() + &"z".repeat(size) + r"]{\a}\a"
            }),
            ("space for an argument", |size| {
                r"\newenvironment{e}[1][z]{\begin{e}}{}\begin{e}".to_owned()
                    + &" ".repeat(size)
                    + "x"
            }),
            ("a last comment", |size| {
                r"\newenvironment{e}[1][z]{\begin{e}}{}\begin{e}%".to_owned() + &"c".repeat(size)
            }),
            ("empty arguments", |size| {
                r"\newcommand{\a}[1]{".to_owned() + &"#1".repeat(size) + "}" + &r"\a{}".repeat(size)
            }),
            ("comments", |size| {
                r"\newcommand{\a}[1]{x}".to_owned() + &"\\a%\n".repeat(size) + &"%".repeat(size)
            }),
        ];
        for (name, shape) in shapes {
            assert_linear(name, 50_000, Duration::from_secs(5), |size| {
                assert!(expand(&shape(size)).is_some(), "{name}");
            });
        }
    }
}
