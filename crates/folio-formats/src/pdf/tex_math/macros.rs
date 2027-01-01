//! Take comments and macros out of a formula before it is parsed. A definition
//! is carried out here and never written, so that the engine gets none. What
//! comes out is source like any other: the closed grammar reads all of it.

use super::{COMMANDS, LATEX_NAMES, TEXT_COMMANDS, is_known_command};
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

/// What macros may add to a formula: this many bytes, and so many more for
/// each byte of its source. A short formula cannot become a long one.
const FREE_EXPANSION: usize = 1_000;
const EXPANSION_FACTOR: usize = 16;

const DEFINITIONS: &[&str] = &["def", "let", "newcommand", "providecommand", "renewcommand"];

/// Names that the grammar gives a structure. A formula may not redefine them.
const STRUCTURE: &[&str] = &[
    "begin", "end", "left", "middle", "right", "over", "of", "text", "limits", "nolimits",
];

const BLANK_LINE: &str = "a blank line";

/// The formula without comments and macros.
pub(super) fn expanded(source: &str, is_for_context: bool) -> Result<Cow<'_, str>, String> {
    let mut source = Cow::Borrowed(source);
    if source.contains('%') {
        source = Cow::Owned(without_comments(&source)?);
    }
    let defines = tokens(&source).any(|token| {
        token
            .strip_prefix('\\')
            .is_some_and(|name| DEFINITIONS.contains(&name))
    });
    if defines {
        source = Cow::Owned(Expander::new(&source, is_for_context).run()?);
    }
    Ok(source)
}

/// Whether the last token is a command of letters, so that a letter after it
/// would change its name. Only the end is looked at, which is longer than any
/// name that the grammar knows.
fn ends_with_word(text: &str) -> bool {
    let start = text.len().saturating_sub(64);
    let start = (start..text.len()).find(|at| text.is_char_boundary(*at));
    let text = &text[start.unwrap_or_default()..];
    let before = text.trim_end_matches(|ch: char| ch.is_ascii_alphabetic());
    let backslashes = before.len() - before.trim_end_matches('\\').len();
    before.len() < text.len() && backslashes % 2 == 1
}

/// A comment goes to the end of its line and takes the spaces at the start of
/// the next one with it.
fn without_comments(source: &str) -> Result<String, String> {
    let mut output = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(at) = rest.find(['\\', '%']) {
        output.push_str(&rest[..at]);
        rest = &rest[at..];
        if rest.starts_with('\\') {
            let end = 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
            output.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        rest = rest.split_once('\n').map_or("", |(_, rest)| rest);
        rest = rest.trim_start_matches([' ', '\t', '\r']);
        if rest.starts_with('\n') {
            return Err(BLANK_LINE.to_owned());
        }
        if rest.starts_with(|ch: char| ch.is_ascii_alphabetic()) && ends_with_word(&output) {
            output.push(' ');
        }
    }
    output.push_str(rest);
    Ok(output)
}

/// Whether this is a backslash and letters.
fn is_word(token: &str) -> bool {
    token
        .strip_prefix('\\')
        .is_some_and(|name| !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphabetic()))
}

/// A command, a parameter such as `#1`, white space or one character.
fn tokens(source: &str) -> impl Iterator<Item = &str> {
    let mut rest = source;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let after = &rest[first.len_utf8()..];
        let length_of =
            |is_part: fn(char) -> bool| after.find(|ch: char| !is_part(ch)).unwrap_or(after.len());
        let next = after.chars().next().map_or(0, char::len_utf8);
        let length = match first {
            '\\' => length_of(|ch| ch.is_ascii_alphabetic()).max(next),
            ' ' | '\t' | '\r' | '\n' => length_of(|ch| matches!(ch, ' ' | '\t' | '\r' | '\n')),
            '#' if after.starts_with(|ch: char| ch.is_ascii_digit()) => 1,
            _ => 0,
        };
        let (token, after) = rest.split_at(first.len_utf8() + length);
        rest = after;
        Some(token)
    })
}

#[derive(Clone, Copy)]
struct Token<'s> {
    text: &'s str,
    /// The meaning that a name had before the formula defined it, as after
    /// `\let`.
    is_original: bool,
}

impl Token<'_> {
    fn is_space(self) -> bool {
        self.text.starts_with([' ', '\t', '\r', '\n'])
    }
}

struct Macro<'s> {
    parameters: usize,
    /// What the first parameter is if it is not given in brackets.
    default: Option<Vec<Token<'s>>>,
    body: Vec<Token<'s>>,
}

/// A group in braces, or the whole formula.
#[derive(Default)]
struct Group {
    /// How many definitions were replaced before it.
    replaced: usize,
    /// How many arguments the last command still takes. A macro that is one of
    /// them is one argument, however long its text is.
    arguments: u8,
    may_have_option: bool,
    /// The arguments that follow an argument in brackets.
    after_option: Option<u8>,
}

type Replaced<'s> = (&'s str, Option<Rc<Macro<'s>>>);

struct Expander<'s> {
    /// What is still to be read, in reverse.
    rest: Vec<Token<'s>>,
    output: String,
    macros: HashMap<&'s str, Rc<Macro<'s>>>,
    replaced: Vec<Replaced<'s>>,
    groups: Vec<Group>,
    /// How many environments and fences are open. TeX forgets a definition at
    /// the end of a cell or fence, so that one in them is refused.
    parts: usize,
    budget: usize,
    is_for_context: bool,
}

impl<'s> Expander<'s> {
    fn new(source: &'s str, is_for_context: bool) -> Self {
        let mut rest: Vec<Token> = tokens(source)
            .map(|text| Token {
                text,
                is_original: false,
            })
            .collect();
        rest.reverse();
        Self {
            rest,
            output: String::with_capacity(source.len()),
            macros: HashMap::new(),
            replaced: Vec::new(),
            groups: vec![Group::default()],
            parts: 0,
            budget: FREE_EXPANSION + EXPANSION_FACTOR * source.len(),
            is_for_context,
        }
    }

    fn run(mut self) -> Result<String, String> {
        while let Some(token) = self.rest.pop() {
            let name = token.text.strip_prefix('\\');
            if let Some(name) = name
                && !token.is_original
            {
                if let Some(definition) = self.macros.get(name).cloned() {
                    self.expand(name, &definition)?;
                    continue;
                }
                if DEFINITIONS.contains(&name) {
                    self.define(name)?;
                    continue;
                }
            }
            self.write(token, name)?;
        }
        Ok(self.output)
    }

    fn write(&mut self, token: Token<'s>, name: Option<&str>) -> Result<(), String> {
        if token.is_space() {
            if token.text.matches('\n').count() > 1 {
                return Err(BLANK_LINE.to_owned());
            }
            self.output.push(' ');
            return Ok(());
        }
        if token.text.starts_with(|ch: char| ch.is_ascii_alphabetic())
            && ends_with_word(&self.output)
        {
            self.output.push(' ');
        }
        self.output.push_str(token.text);
        let Some(group) = self.groups.last_mut() else {
            return Err("a closing brace without an opening one".to_owned());
        };
        let may_have_option = std::mem::take(&mut group.may_have_option);
        match token.text {
            "[" if may_have_option => {
                group.after_option = Some(std::mem::take(&mut group.arguments));
            }
            "]" if group.after_option.is_some() => {
                group.arguments = group.after_option.take().unwrap_or_default();
            }
            "{" => {
                group.arguments = group.arguments.saturating_sub(1);
                let replaced = self.replaced.len();
                self.groups.push(Group {
                    replaced,
                    ..Group::default()
                });
            }
            "}" => {
                let replaced = group.replaced;
                self.groups.pop();
                while self.replaced.len() > replaced {
                    match self.replaced.pop() {
                        Some((name, Some(outer))) => self.macros.insert(name, outer),
                        Some((name, None)) => self.macros.remove(name),
                        None => None,
                    };
                }
            }
            _ => match name {
                Some(name) => {
                    group.arguments = match arguments(name) {
                        0 => group.arguments.saturating_sub(1),
                        arguments => arguments,
                    };
                    group.may_have_option =
                        matches!(name, "sqrt" | "xleftarrow" | "xrightarrow" | "smash");
                    match name {
                        "begin" | "left" => self.parts += 1,
                        "end" | "right" => self.parts = self.parts.saturating_sub(1),
                        _ => {}
                    }
                }
                None => group.arguments = group.arguments.saturating_sub(1),
            },
        }
        Ok(())
    }

    fn skip_spaces(&mut self) {
        while self.rest.last().is_some_and(|token| token.is_space()) {
            self.rest.pop();
        }
    }

    fn take(&mut self, text: &str) -> bool {
        let is_next = self.rest.last().is_some_and(|token| token.text == text);
        if is_next {
            self.rest.pop();
        }
        is_next
    }

    /// What stands between braces, or one token.
    fn argument(&mut self, name: &str) -> Result<Vec<Token<'s>>, String> {
        self.skip_spaces();
        match self.rest.pop() {
            Some(token) if token.text == "{" => self.until("}", name),
            Some(token) if token.text != "}" => {
                if is_word(token.text) {
                    self.skip_spaces();
                }
                Ok(vec![token])
            }
            _ => Err(format!("\\{name} without all of its arguments")),
        }
    }

    /// Everything before this token outside of braces.
    fn until(&mut self, end: &str, name: &str) -> Result<Vec<Token<'s>>, String> {
        let mut content = Vec::new();
        let mut depth = 0_usize;
        while let Some(token) = self.rest.pop() {
            match token.text {
                text if text == end && depth == 0 => return Ok(content),
                "{" => depth += 1,
                "}" if depth == 0 => break,
                "}" => depth -= 1,
                _ => {}
            }
            content.push(token);
        }
        Err(format!("\\{name} without the end of an argument"))
    }

    fn spend(&mut self, amount: usize) -> Result<(), String> {
        self.budget = self
            .budget
            .checked_sub(amount)
            .ok_or("macros that make the formula too long")?;
        Ok(())
    }

    fn push(&mut self, token: Token<'s>) -> Result<(), String> {
        self.spend(token.text.len())?;
        self.rest.push(token);
        Ok(())
    }

    /// Put the text of a macro in the place of its name.
    fn expand(&mut self, name: &str, definition: &Macro<'s>) -> Result<(), String> {
        self.spend(1)?;
        let mut given = Vec::new();
        if let Some(default) = &definition.default {
            self.skip_spaces();
            given.push(if self.take("[") {
                self.until("]", name)?
            } else {
                default.clone()
            });
            self.spend(default.len())?;
        }
        while given.len() < definition.parameters {
            given.push(self.argument(name)?);
        }
        if definition.parameters == 0 && name.ends_with(|ch: char| ch.is_ascii_alphabetic()) {
            self.skip_spaces();
        }
        let is_argument = self.groups.last().is_some_and(|group| group.arguments > 0);
        if is_argument && definition.parameters > 0 {
            // TeX takes only the name for the argument.
            return Err(format!("\\{name} as an argument without braces"));
        }
        let brace = |text| Token {
            text,
            is_original: false,
        };
        if is_argument {
            self.push(brace("}"))?;
        }
        for &token in definition.body.iter().rev() {
            match token.text.strip_prefix('#') {
                None => self.push(token)?,
                Some(number) => {
                    let argument = number
                        .parse::<usize>()
                        .ok()
                        .and_then(|number| given.get(number.checked_sub(1)?))
                        .ok_or_else(|| format!("\\{name} with {} in its text", token.text))?;
                    for &token in argument.iter().rev() {
                        self.push(token)?;
                    }
                }
            }
        }
        if is_argument {
            self.push(brace("{"))?;
        }
        Ok(())
    }

    fn define(&mut self, command: &str) -> Result<(), String> {
        if self.parts > 0 {
            return Err(format!(
                "\\{command} inside of an environment or of \\left and \\right"
            ));
        }
        if self.is_for_context && !matches!(command, "def" | "let") {
            return Err(format!(
                "\\{command} is not a supported command with context"
            ));
        }
        let is_latex = !matches!(command, "def" | "let");
        if is_latex {
            self.take("*");
        }
        self.skip_spaces();
        let in_braces = is_latex && self.take("{");
        self.skip_spaces();
        let name = self
            .rest
            .pop()
            .filter(|token| is_word(token.text))
            .map(|token| &token.text[1..])
            .ok_or_else(|| format!("\\{command} without a name of letters"))?;
        self.skip_spaces();
        if in_braces && !self.take("}") {
            return Err(format!("\\{command} without a name of letters"));
        }
        if STRUCTURE.contains(&name) || DEFINITIONS.contains(&name) {
            return Err(format!("\\{command} of \\{name}"));
        }
        let definition = match command {
            "let" => self.equal(name)?,
            "def" => self.plain_definition(name)?,
            _ => self.latex_definition(name)?,
        };
        let is_defined =
            self.macros.contains_key(name) || is_known_command(name) || LATEX_NAMES.contains(&name);
        match command {
            "newcommand" if is_defined => {
                return Err(format!(
                    "\\newcommand of \\{name}, which is defined already"
                ));
            }
            "renewcommand" if !is_defined => {
                return Err(format!("\\renewcommand of \\{name}, which is not defined"));
            }
            // What LaTeX has under this name is not in the tables.
            "providecommand" if LATEX_NAMES.contains(&name) && !self.macros.contains_key(name) => {
                return Err(format!(
                    "\\providecommand of \\{name}, which is defined already"
                ));
            }
            "providecommand" if is_defined => return Ok(()),
            _ => {}
        }
        let outer = self.macros.insert(name, Rc::new(definition));
        self.replaced.push((name, outer));
        Ok(())
    }

    /// `\let\name=\other`: the meaning that the other one has now.
    fn equal(&mut self, name: &str) -> Result<Macro<'s>, String> {
        if self.take("=") {
            self.skip_spaces();
        }
        let token = self
            .rest
            .pop()
            .filter(|token| !matches!(token.text, "{" | "}") && !token.text.starts_with('#'))
            .ok_or_else(|| format!("\\let\\{name} without a command after it"))?;
        let other = token.text.strip_prefix('\\').unwrap_or_default();
        if STRUCTURE.contains(&other) || DEFINITIONS.contains(&other) {
            return Err(format!("\\let\\{name} to \\{other}"));
        }
        if let Some(other) = self.macros.get(other).filter(|_| !token.is_original) {
            let other = Rc::clone(other);
            self.spend(other.body.len())?;
            return Ok(Macro {
                parameters: other.parameters,
                default: other.default.clone(),
                body: other.body.clone(),
            });
        }
        Ok(Macro {
            parameters: 0,
            default: None,
            body: vec![Token {
                is_original: true,
                ..token
            }],
        })
    }

    /// `\def\name#1#2{text}`, with nothing between the parameters.
    fn plain_definition(&mut self, name: &str) -> Result<Macro<'s>, String> {
        let mut parameters = 0;
        while let Some(token) = self.rest.pop() {
            if token.text == "{" {
                return Ok(Macro {
                    parameters,
                    default: None,
                    body: self.until("}", name)?,
                });
            }
            parameters += 1;
            let number = token.text.strip_prefix('#').map(str::parse::<usize>);
            if number != Some(Ok(parameters)) {
                break;
            }
        }
        Err(format!("\\def\\{name} with more than plain parameters"))
    }

    /// `{\name}[count][default]{text}`.
    fn latex_definition(&mut self, name: &str) -> Result<Macro<'s>, String> {
        let mut parameters = 0;
        let mut default = None;
        if self.take("[") {
            let count = self.until("]", name)?;
            parameters = match &count[..] {
                [count] => count.text.parse().ok(),
                _ => None,
            }
            .ok_or_else(|| format!("the definition of \\{name} without a number of parameters"))?;
            self.skip_spaces();
            if parameters > 0 && self.take("[") {
                default = Some(self.until("]", name)?);
            }
        }
        Ok(Macro {
            parameters,
            default,
            body: self.argument(name)?,
        })
    }
}

/// How many arguments a command takes without the help of braces.
fn arguments(name: &str) -> u8 {
    match name {
        "sqrt" | "operatorname" | "ensuremath" => 1,
        "sideset" | "textcolor" | "href" => 2,
        "genfrac" => 6,
        _ if TEXT_COMMANDS.contains(&name) => 1,
        _ => COMMANDS
            .iter()
            .find(|(command, ..)| *command == name)
            .map_or(0, |(_, arguments, _)| *arguments),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(source: &str) -> Result<String, String> {
        expanded(source, false).map(Cow::into_owned)
    }

    #[test]
    fn comments_end_with_their_line() {
        for (source, expected) in [
            ("a % c\n+b", "a +b"),
            ("a % c\n  \t+b % d\r\n c", "a +b c"),
            ("a %", "a "),
            (r"a \% b", r"a \% b"),
            ("a \\\\% c\nb", r"a \\b"),
            ("\\alpha% c\nb", r"\alpha b"),
            ("\\alpha% c\n% d\nb", r"\alpha b"),
            ("x% c\nb", "xb"),
            ("\\alpha x% c\nb", r"\alpha xb"),
        ] {
            assert_eq!(result(source).as_deref(), Ok(expected), "{source:?}");
        }
        assert_eq!(result("a % c\n\n b"), Err(BLANK_LINE.to_owned()));
    }

    #[test]
    fn macros_are_replaced_as_tex_does() {
        for (source, expected) in [
            (r"\newcommand{\q}{z}\q x", "zx"),
            (r"\newcommand*\q{\alpha}\q x", r"\alpha x"),
            (
                r"\newcommand{\q}[1]{\mathbf{#1}}\q{a}+\q b",
                r"\mathbf{a}+\mathbf{b}",
            ),
            (
                r"\newcommand{\q}[2][x]{#1_{#2}}\q{a}+\q[y]{b}",
                "x_{a}+y_{b}",
            ),
            (
                r"\renewcommand{\epsilon}{\varepsilon}\epsilon",
                r"\varepsilon",
            ),
            (r"\providecommand{\alpha}{z}\alpha", r"\alpha"),
            (r"\providecommand{\R}{\mathbb R}\R", r"\mathbb R"),
            (r"\def\q#1#2{#2#1}\q{a}bc", "bac"),
            (r"\def\a{1}{\def\a{2}\a}\a", "{2}1"),
            (r"\def\q{\bf}\q x", r"\bf x"),
            (r"\def\q{ab}\frac\q2 \q", r"\frac{ab}2 ab"),
            (r"\def\q{ab}\sqrt[\q]\q\q", r"\sqrt[ab]{ab}ab"),
            (r"\def\q{ab}x^\q", "x^ab"),
            (r"\def\b{c}\def\a{\b}\def\b{d}\a", "d"),
            (r"\def\b{c}\let\a\b\def\b{d}\a", "c"),
            (
                r"\let\old=\vec\renewcommand{\vec}[1]{\old{#1}}\vec{x}",
                r"\vec{x}",
            ),
            (r"\def\x{\def\y{z}}\x\y", "z"),
        ] {
            assert_eq!(result(source).as_deref(), Ok(expected), "{source}");
        }
    }

    #[test]
    fn definitions_that_mean_more_are_refused() {
        for source in [
            r"\newcommand{\alpha}{z}",
            r"\newcommand{\d}{z}",
            r"\providecommand{\d}{z}",
            r"\renewcommand{\nope}{z}",
            r"\def\begin{z}",
            r"\def\def{z}",
            r"\let\q\def",
            r"\let\q\begin",
            r"\let\q{",
            r"\def\,{z}",
            r"\def\q a{z}",
            r"\def\q#2{z}",
            r"\def\q#1#{z}",
            r"\def\q",
            r"\def\q{",
            r"\newcommand{\q}[x]{z}",
            r"\newcommand{\q x}{z}",
            r"\newcommand\q{#1}\q",
            r"\def\q#1{#1}\q",
            r"\def\q#1{#1}{\q}",
            r"\def\q#1{#1}\frac\q{a}2",
            r"\begin{matrix}\def\q{z}\q\end{matrix}",
            r"\left(\def\q{z}\q\right)",
        ] {
            assert!(result(source).is_err(), "{source}");
        }
        assert!(expanded(r"\newcommand\q{z}\q", true).is_err());
        assert_eq!(expanded(r"\def\q{z}\q", true).as_deref(), Ok("z"));
    }

    #[test]
    fn macros_cannot_run_long_or_grow_large() {
        for source in [
            r"\def\q{\q}\q",
            r"\def\q{\q\q}\q",
            r"\def\q#1{\q{#1#1}}\q{xx}",
            r"\def\q{}\def\r{\q\r}\r",
            r"\def\a{xxxxxxxxxx}\def\b{\a\a\a\a\a\a\a\a\a\a}\def\c{\b\b\b\b\b\b\b\b\b\b}\def\e{\c\c\c\c\c\c}\e\e",
        ] {
            let error = result(source).unwrap_err();
            assert!(error.contains("too long"), "{source}: {error}");
        }
        let uses = r"\q{x}+".repeat(8_000);
        let source = format!(r"\def\q#1{{\mathbf{{#1}}}}{uses}");
        let output = result(&source).unwrap();
        assert!(output.len() < 2 * source.len() + FREE_EXPANSION);
    }
}
