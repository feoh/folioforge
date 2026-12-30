//! Macros and environments that raw TeX defines, and their expansion.
use super::tex::{
    EVALUATIONS, Groups, body_group, command, group, inline_command, is_math_environment,
    reads_argument, skip_spaces, toggle, verbatim_command,
};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Total macro replacements allowed for one expansion.
const MAX_REPLACEMENTS: usize = 2000;
const MAX_EXPANDED_BYTES: usize = 1024 * 1024;

/// Environments whose text is not TeX.
const VERBATIM_ENVIRONMENTS: &[&str] = &["Verbatim", "lstlisting", "minted", "verbatim"];

#[derive(Debug)]
struct Macro {
    parameters: Parameters,
    body: String,
}

impl Macro {
    fn constant(body: String) -> Self {
        Self {
            parameters: Parameters::Numbered(0, None),
            body,
        }
    }
}

#[derive(Debug)]
enum Parameters {
    /// This many, of which the first can have a default.
    Numbered(usize, Option<String>),
    /// The parameter text of `\def`.
    Pattern(String),
    Document(Vec<Parameter>),
}

/// A parameter of `\NewDocumentCommand`.
#[derive(Debug)]
enum Parameter {
    Mandatory,
    /// In braces or between two of the same character.
    Verbatim,
    /// No use of the macro can match this one.
    Unknown,
    /// Between two characters, with the value that stands for a missing one.
    Delimited(char, char, String),
    /// Whether this character is there.
    Mark(char),
    /// An argument after this character, or its default.
    Embellishment(char, String),
}

/// What a definition does if the name has a meaning already.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Existing {
    Replace,
    Keep,
    /// Keep it, except for a new one in a group, and tell the user.
    Report,
}

enum Meaning {
    Macro(Macro),
    /// The body has to be expanded first.
    Expanded(String),
    /// That of the control sequence with this name, or else these characters.
    Alias(String, String),
    /// Of the begin and the end of an environment.
    Environment(Macro, Macro),
}

struct Definition {
    name: String,
    meaning: Meaning,
    existing: Existing,
    is_global: bool,
    /// Whether a warning tells where it is.
    is_placed: bool,
    length: usize,
}

#[derive(Clone, Debug)]
struct Defined {
    definition: Rc<Macro>,
    /// Number of groups around the definition.
    level: usize,
}

/// The macros known at one place of the document. The begin and the end of an
/// environment are macros with names such as `begin{proof}`.
#[derive(Default)]
pub(super) struct Macros {
    defined: HashMap<String, Defined>,
    /// What each definition replaced.
    replaced: Vec<(String, Option<Defined>)>,
    /// How many definitions came before each open group.
    groups: Vec<usize>,
}

impl Macros {
    /// Where to go back to if what is read next turns out to be something else.
    pub(super) fn checkpoint(&self) -> usize {
        self.replaced.len()
    }

    pub(super) fn restore(&mut self, checkpoint: usize) {
        for (name, previous) in self.replaced.drain(checkpoint..).rev() {
            match previous {
                Some(previous) => self.defined.insert(name, previous),
                None => self.defined.remove(&name),
            };
        }
    }

    fn close_group(&mut self) {
        let level = self.groups.len();
        let Some(start) = self.groups.pop() else {
            return;
        };
        for (name, previous) in self.replaced.drain(start..).rev() {
            // A global definition stays.
            if self
                .defined
                .get(&name)
                .is_some_and(|defined| defined.level < level)
            {
                continue;
            }
            match previous {
                Some(previous) => self.defined.insert(name, previous),
                None => self.defined.remove(&name),
            };
        }
    }

    /// Whether `name` stays as it is although the user wants to define it.
    fn define(
        &mut self,
        name: String,
        definition: Rc<Macro>,
        existing: Existing,
        is_global: bool,
    ) -> bool {
        let level = if is_global { 0 } else { self.groups.len() };
        let known = self.defined.get(&name).map(|defined| defined.level);
        let is_reported = known.is_some() && existing == Existing::Report;
        let is_defined = match existing {
            Existing::Replace => true,
            Existing::Keep => known.is_none(),
            // A group can have its own macro of the same name.
            Existing::Report => known != Some(level),
        };
        if is_defined {
            let previous = self
                .defined
                .insert(name.clone(), Defined { definition, level });
            if level == self.groups.len() {
                self.replaced.push((name, previous));
            }
        }
        is_reported
    }

    fn record(&mut self, definition: Definition) -> Option<Ignored> {
        let Definition {
            name,
            meaning,
            existing,
            is_global,
            is_placed,
            ..
        } = definition;
        let macro_ = match meaning {
            Meaning::Macro(definition) => Rc::new(definition),
            Meaning::Expanded(body) => Rc::new(Macro::constant(expand(&body, self))),
            Meaning::Alias(target, text) => self.defined.get(&target).map_or_else(
                || Rc::new(Macro::constant(text)),
                |known| Rc::clone(&known.definition),
            ),
            Meaning::Environment(begin, end) => {
                self.define(end_name(&name), Rc::new(end), existing, is_global);
                let begin_name = begin_name(&name);
                return self
                    .define(begin_name, Rc::new(begin), existing, is_global)
                    .then_some(Ignored {
                        name,
                        offset: 0,
                        is_placed,
                    });
            }
        };
        self.define(name.clone(), macro_, existing, is_global)
            .then(|| Ignored {
                name: format!("\\{name}"),
                offset: 0,
                is_placed,
            })
    }
}

fn begin_name(environment: &str) -> String {
    format!("begin{{{environment}}}")
}

fn end_name(environment: &str) -> String {
    format!("end{{{environment}}}")
}

/// A definition without effect, since the name has a meaning already.
pub(super) struct Ignored {
    pub name: String,
    /// Where in the source it is, or the macro that it comes from.
    pub offset: usize,
    /// Pandoc does not tell the place of others.
    pub is_placed: bool,
}

/// An `\iftoggle` in raw TeX. Pandoc knows no toggle, also not one that the document
/// defines.
pub(super) struct UndefinedToggle {
    pub name: String,
    /// The place in the source that Pandoc names.
    pub offset: usize,
}

/// Raw TeX with its macros expanded, and what there is to tell about it.
pub(super) struct Expanded {
    pub text: String,
    pub ignored: Vec<Ignored>,
    /// Pandoc reads raw TeX twice, so those in the source come first and then all
    /// of them, with the macros in their names expanded.
    pub toggles: Vec<UndefinedToggle>,
}

/// Whether a command with this name can only be the start of a definition.
pub(super) fn is_definition(name: &str) -> bool {
    matches!(
        name,
        "global" | "def" | "gdef" | "edef" | "xdef" | "let" | "DeclareMathOperator"
    ) || on_existing(name).is_some()
}

/// Whether it is text without a complete definition. Those of `xparse` are commands
/// like any unknown one then.
pub(super) fn needs_definition(name: &str) -> bool {
    is_definition(name) && !name.contains("Document")
}

/// What a command with the grammar of `\newcommand` does with a known name.
fn on_existing(name: &str) -> Option<Existing> {
    Some(match name {
        "newcommand"
        | "DeclareRobustCommand"
        | "NewDocumentCommand"
        | "newenvironment"
        | "NewDocumentEnvironment" => Existing::Report,
        "providecommand"
        | "ProvideDocumentCommand"
        | "provideenvironment"
        | "ProvideDocumentEnvironment" => Existing::Keep,
        "renewcommand"
        | "RenewDocumentCommand"
        | "DeclareDocumentCommand"
        | "renewenvironment"
        | "RenewDocumentEnvironment"
        | "DeclareDocumentEnvironment" => Existing::Replace,
        _ => return None,
    })
}

/// The length of the definition at the start of `text`.
pub(super) fn definition_length(text: &str) -> Option<usize> {
    definition(text).map(|definition| definition.length)
}

/// The same in a paragraph, where `\long` stands for itself.
pub(super) fn inline_definition_length(text: &str) -> Option<usize> {
    let is_long = command(text).is_some_and(|(name, _)| name == "long");
    definition_length(text).filter(|_| !is_long)
}

/// Whether a macro stands for the command of a definition that does not follow.
pub(super) fn is_unfinished_definition(text: &str) -> bool {
    command(text).is_some_and(|(name, _)| needs_definition(name))
        && definition_length(text).is_none()
}

/// The name of the control sequence at the start of `text`, and its length.
fn control(text: &str) -> Option<(&str, usize)> {
    command(text).or_else(|| {
        let length = text.strip_prefix('\\')?.chars().next()?.len_utf8();
        Some((&text[1..=length], 1 + length))
    })
}

/// The place after a control sequence and the spaces that belong to it.
fn after_control(text: &str, at: usize) -> Option<usize> {
    let (name, length) = control(&text[at..])?;
    let end = at + length;
    Some(if name.starts_with(char::is_alphabetic) {
        skip_spaces(text, end)
    } else {
        end
    })
}

/// The place after spaces, line ends and comments.
fn skip_ignored(text: &str, mut at: usize) -> usize {
    loop {
        at += text[at..].len() - text[at..].trim_start_matches([' ', '\t', '\n']).len();
        if !text[at..].starts_with('%') {
            return at;
        }
        at += text[at..].find('\n').unwrap_or(text.len() - at);
    }
}

/// The group at `at` without its braces, and its end. Empty lines can be in it.
fn braced(text: &str, at: usize) -> Option<(&str, usize)> {
    let at = skip_ignored(text, at);
    let end = at + body_group(&text[at..])?;
    Some((&text[at + 1..end - 1], end))
}

/// The end of the group at `at` with its text, or of the character or control
/// sequence there.
fn argument(text: &str, at: usize) -> Option<(&str, usize)> {
    let at = skip_ignored(text, at);
    braced(text, at).or_else(|| token(text, at).map(|end| (&text[at..end], end)))
}

fn token(text: &str, at: usize) -> Option<usize> {
    match text[at..].chars().next()? {
        '\\' => after_control(text, at),
        '{' | '}' | '#' | '$' | '&' | '^' | '_' | '~' | ' ' | '\t' | '\n' | '%' => None,
        ch => Some(at + ch.len_utf8()),
    }
}

/// The text between brackets after what TeX ignores.
fn option(text: &str, at: usize) -> Option<(&str, usize)> {
    let at = skip_ignored(text, at);
    let length = group(&text[at..], '[', ']')?;
    Some((&text[at + 1..at + length - 1], at + length))
}

/// The control sequence that a definition is for.
fn defined_name(text: &str, at: usize) -> Option<(&str, usize)> {
    let at = skip_spaces(text, at);
    if !text[at..].starts_with('{') {
        let (name, _) = control(&text[at..])?;
        return Some((name, after_control(text, at)?));
    }
    let start = skip_ignored(text, at + 1);
    let (name, length) = control(&text[start..])?;
    let end = skip_ignored(text, start + length);
    text[end..].starts_with('}').then_some((name, end + 1))
}

/// The number of parameters and the default of the first one.
fn numbered(text: &str, at: usize) -> (Parameters, usize) {
    let Some((count, at)) = option(text, at) else {
        return (Parameters::Numbered(0, None), at);
    };
    let count = count.trim().parse().unwrap_or(0);
    match option(text, at) {
        Some((default, at)) => (Parameters::Numbered(count, Some(default.to_owned())), at),
        None => (Parameters::Numbered(count, None), at),
    }
}

/// The parameters that `\NewDocumentCommand` declares.
fn document_parameters(specification: &str) -> Vec<Parameter> {
    const NO_VALUE: &str = "\\NoValue ";
    let mut parameters = Vec::new();
    let mut at = 0;
    let next = |at: &mut usize| {
        let ch = specification[*at..].chars().next()?;
        *at += ch.len_utf8();
        Some(ch)
    };
    while let Some(kind) = next(&mut at) {
        let value = |at: &mut usize| {
            let (value, end) = argument(specification, *at)?;
            *at = end;
            Some(value.to_owned())
        };
        match kind {
            '+' | '!' | '>' | ' ' | '\t' | '\n' => {}
            'm' => parameters.push(Parameter::Mandatory),
            'v' => parameters.push(Parameter::Verbatim),
            's' => parameters.push(Parameter::Mark('*')),
            'o' => parameters.push(Parameter::Delimited('[', ']', NO_VALUE.into())),
            'O' => {
                let default = value(&mut at).unwrap_or_default();
                parameters.push(Parameter::Delimited('[', ']', default));
            }
            't' => parameters.extend(next(&mut at).map(Parameter::Mark)),
            'd' | 'r' | 'D' | 'R' => {
                let (Some(open), Some(close)) = (next(&mut at), next(&mut at)) else {
                    break;
                };
                let default = if kind.is_ascii_uppercase() {
                    value(&mut at).unwrap_or_default()
                } else {
                    NO_VALUE.into()
                };
                parameters.push(Parameter::Delimited(open, close, default));
            }
            'e' | 'E' => {
                let marks = value(&mut at).unwrap_or_default();
                let defaults = if kind == 'E' { value(&mut at) } else { None };
                let defaults = defaults.unwrap_or_default();
                let mut from = 0;
                for mark in marks.chars().filter(|ch| *ch != ' ') {
                    let default = argument(&defaults, from).map_or(NO_VALUE, |(default, end)| {
                        from = end;
                        default
                    });
                    parameters.push(Parameter::Embellishment(mark, default.to_owned()));
                }
            }
            _ => parameters.push(Parameter::Unknown),
        }
    }
    parameters
}

/// The definition at the start of `text`. Its name is on the same line, and the
/// rest can come after line ends and comments.
fn definition(text: &str) -> Option<Definition> {
    let (kind, length) = command(text)?;
    let is_prefixed = |next: &str| match kind {
        "long" => {
            matches!(next, "long" | "global" | "def" | "gdef" | "edef" | "xdef")
        }
        _ => matches!(next, "def" | "gdef" | "edef" | "xdef" | "let"),
    };
    let existing = on_existing(kind);
    match kind {
        "long" | "global" => {
            let next = skip_spaces(text, length);
            command(&text[next..]).filter(|(name, _)| is_prefixed(name))?;
            let mut definition = definition(&text[next..])?;
            definition.is_global |= kind == "global";
            definition.length += next;
            Some(definition)
        }
        "def" | "gdef" | "edef" | "xdef" => {
            let at = skip_spaces(text, length);
            let (name, _) = control(&text[at..])?;
            let start = after_control(text, at)?;
            let mut opening = start;
            // Without parameters a character or a command can be the body.
            if matches!(kind, "edef" | "xdef")
                && !text[start..].starts_with('{')
                && let Some(end) = token(text, start)
            {
                return Some(Definition {
                    name: name.to_owned(),
                    meaning: Meaning::Expanded(text[start..end].to_owned()),
                    existing: Existing::Replace,
                    is_global: kind == "xdef",
                    is_placed: true,
                    length: end,
                });
            }
            loop {
                opening = match text[opening..].chars().next()? {
                    '{' => break,
                    '\\' => after_control(text, opening)?,
                    '}' | '%' | ' ' | '\t' | '\n' => return None,
                    ch => opening + ch.len_utf8(),
                };
            }
            let end = opening + body_group(&text[opening..])?;
            let pattern = &text[start..opening];
            let body = text[opening + 1..end - 1].to_owned();
            let meaning = if matches!(kind, "edef" | "xdef") {
                pattern.is_empty().then_some(Meaning::Expanded(body))?
            } else {
                Meaning::Macro(Macro {
                    // In the text of a macro the number signs are doubled.
                    body: if pattern.contains("##") {
                        body.replace("##", "#")
                    } else {
                        body
                    },
                    parameters: Parameters::Pattern(pattern.replace("##", "#")),
                })
            };
            Some(Definition {
                name: name.to_owned(),
                meaning,
                existing: Existing::Replace,
                is_global: matches!(kind, "gdef" | "xdef"),
                is_placed: true,
                length: end,
            })
        }
        "let" => {
            let at = skip_spaces(text, length);
            let (name, _) = control(&text[at..])?;
            let mut at = skip_ignored(text, after_control(text, at)?);
            if text[at..].starts_with('=') {
                at = skip_ignored(text, at + 1);
            }
            let end = token(text, at)?;
            let target = control(&text[at..]).map_or("", |(target, _)| target);
            Some(Definition {
                name: name.to_owned(),
                meaning: Meaning::Alias(target.to_owned(), text[at..end].to_owned()),
                existing: Existing::Replace,
                is_global: false,
                is_placed: true,
                length: end,
            })
        }
        _ if kind.ends_with("nvironment") => {
            let existing = existing?;
            let at = skip_ignored(text, Groups::new(text).after_star(length));
            let name_end = at + group(&text[at..], '{', '}')?;
            let name = text[at + 1..name_end - 1].trim();
            let is_document = kind.ends_with("DocumentEnvironment");
            let (parameters, at) = if is_document {
                let (specification, at) = braced(text, name_end)?;
                (Parameters::Document(document_parameters(specification)), at)
            } else {
                numbered(text, name_end)
            };
            let body = if is_document { braced } else { argument };
            let (begin, at) = body(text, at)?;
            let (end, length) = body(text, at)?;
            // Only here the end can use the arguments, so it is kept with them.
            let (begin, end) = if is_document {
                let end_macro = format!("\\pandocxparseenvend{name} ");
                (format!("\\def{end_macro}{{{end}}}{begin}"), end_macro)
            } else {
                (begin.to_owned(), end.to_owned())
            };
            Some(Definition {
                name: name.to_owned(),
                meaning: Meaning::Environment(
                    Macro {
                        parameters,
                        body: format!("\\bgroup {begin}"),
                    },
                    Macro::constant(end + "\\egroup "),
                ),
                existing,
                is_global: false,
                is_placed: is_document,
                length,
            })
        }
        _ => {
            let is_operator = kind == "DeclareMathOperator";
            let existing = existing.or(is_operator.then_some(Existing::Report))?;
            let at = Groups::new(text).after_star(length);
            let (name, at) = defined_name(text, at)?;
            let (parameters, at) = if kind.ends_with("DocumentCommand") {
                let (specification, at) = braced(text, at)?;
                (Parameters::Document(document_parameters(specification)), at)
            } else {
                numbered(text, at)
            };
            let (body, length) = argument(text, at)?;
            let body = if is_operator {
                format!("\\mathop{{\\mathrm{{{body}}}}}")
            } else {
                body.to_owned()
            };
            Some(Definition {
                name: name.to_owned(),
                meaning: Meaning::Macro(Macro { parameters, body }),
                existing,
                is_global: false,
                is_placed: true,
                length,
            })
        }
    }
}

fn is_built_in(name: &str) -> bool {
    matches!(name, "UseName" | "expandafter" | "xspace") || EVALUATIONS.contains(&name)
}

/// What TeX puts in the place of the command `name`, which is `length` bytes long at
/// the start of `text`, and how much of the text that takes the place of.
fn built_in(name: &str, text: &str, length: usize) -> Option<(String, usize)> {
    let next = skip_spaces(text, length);
    let rest = &text[next..];
    match name {
        "expandafter" => Some((String::new(), next)),
        "xspace" if rest.is_empty() => Some((String::new(), length)),
        "xspace" => {
            let space = if rest.starts_with(char::is_alphanumeric) {
                " "
            } else {
                ""
            };
            Some((space.into(), next))
        }
        "UseName" => {
            let (used, end) = braced(text, length)?;
            Some((format!("\\{used} "), end))
        }
        _ => {
            let end = group(rest, '{', '}')?;
            Some((evaluated(&rest[1..end - 1])?, next + end))
        }
    }
}

/// The value of a sum of whole numbers, or the word that `text` is. Pandoc drops what
/// follows anything else, so that has none.
fn evaluated(text: &str) -> Option<String> {
    let is_word = text.chars().all(char::is_alphanumeric);
    if is_word || inline_command(text) == Some(text.len()) {
        return Some(text.to_owned());
    }
    let sum: String = text.split_whitespace().collect();
    let (value, rest) = sum_value(&sum, 0)?;
    (rest.is_empty() && value >= 0).then(|| value.to_string())
}

/// Parentheses in a sum nested deeper than this are not read.
const MAX_SUM_DEPTH: usize = 32;

fn sum_value(text: &str, depth: usize) -> Option<(i64, &str)> {
    let (mut value, mut rest) = product_value(text, depth)?;
    while let Some(sign) = rest.chars().next().filter(|ch| matches!(ch, '+' | '-')) {
        let (next, after) = product_value(&rest[1..], depth)?;
        value = if sign == '+' {
            value.checked_add(next)?
        } else {
            value.checked_sub(next)?
        };
        rest = after;
    }
    Some((value, rest))
}

fn product_value(text: &str, depth: usize) -> Option<(i64, &str)> {
    let factor = |text| -> Option<(i64, &str)> {
        if let Some(inner) = str::strip_prefix(text, '(') {
            let (value, rest) = (depth < MAX_SUM_DEPTH)
                .then(|| sum_value(inner, depth + 1))
                .flatten()?;
            return Some((value, rest.strip_prefix(')')?));
        }
        let digits = text.len()
            - text
                .trim_start_matches(|ch: char| ch.is_ascii_digit())
                .len();
        Some((text[..digits].parse().ok()?, &text[digits..]))
    };
    let (mut value, mut rest) = factor(text)?;
    while let Some(sign) = rest.chars().next().filter(|ch| matches!(ch, '*' | '/')) {
        let (next, after) = factor(&rest[1..])?;
        value = if sign == '*' {
            value.checked_mul(next)?
        } else {
            // TeX rounds a half away from zero.
            let twice = value.checked_mul(2)?.checked_add(next)?;
            twice.checked_div(next.checked_mul(2)?)?
        };
        rest = after;
    }
    Some((value, rest))
}

/// Expand macros in a formula, where definitions have no effect.
pub(super) fn expand(text: &str, macros: &Macros) -> String {
    let has_built_in = || {
        text.match_indices('\\')
            .any(|(at, _)| command(&text[at..]).is_some_and(|(name, _)| is_built_in(name)))
    };
    if !text.contains('\\') || macros.defined.is_empty() && !has_built_in() {
        return text.to_owned();
    }
    Expander::new(text).run(&mut Known::Formula(macros))
}

/// Expand macros in raw TeX and record what it defines.
pub(super) fn expand_code(text: &str, macros: &mut Macros) -> Expanded {
    let mut expander = Expander::new(text);
    let groups = macros.groups.len();
    let expanded = expander.run(&mut Known::Code(macros));
    while macros.groups.len() > groups {
        macros.close_group();
    }
    let mut toggles = expander.source_toggles;
    toggles.append(&mut expander.expanded_toggles);
    Expanded {
        text: expanded,
        ignored: expander.ignored,
        toggles,
    }
}

/// The macros, and whether the text can define more.
enum Known<'a> {
    Formula(&'a Macros),
    Code(&'a mut Macros),
}

impl Known<'_> {
    fn get(&self, name: &str) -> Option<Rc<Macro>> {
        let macros = match self {
            Self::Formula(macros) => macros,
            Self::Code(macros) => &**macros,
        };
        macros
            .defined
            .get(name)
            .map(|defined| Rc::clone(&defined.definition))
    }
}

/// Text in which definitions have no effect.
#[derive(Clone, PartialEq)]
enum Unread {
    /// Braces of an argument of an unknown command, with the number around them.
    Argument(usize),
    /// Options of an unknown command.
    Options,
    Math,
    /// What comes after the end of the document.
    Epilogue,
    /// A formula from the begin to the end of this environment.
    MathEnvironment(String),
}

struct Expander {
    pending: String,
    at: usize,
    out: String,
    length: usize,
    /// How much of `pending` at its end is still the source.
    source_left: usize,
    /// Where in the source the last macro was.
    last_use: usize,
    replacements: usize,
    ignored: Vec<Ignored>,
    source_toggles: Vec<UndefinedToggle>,
    expanded_toggles: Vec<UndefinedToggle>,
}

impl Expander {
    fn new(text: &str) -> Self {
        Self {
            pending: text.to_owned(),
            at: 0,
            out: String::with_capacity(text.len()),
            length: text.len(),
            source_left: text.len(),
            last_use: 0,
            replacements: 0,
            ignored: Vec::new(),
            source_toggles: Vec::new(),
            expanded_toggles: Vec::new(),
        }
    }

    /// Record the `\iftoggle` at the current place, if it is complete.
    fn record_toggle(&mut self, macros: &Macros) {
        let rest = &self.pending[self.at..];
        let Some((name, length)) = toggle(rest) else {
            return;
        };
        let is_source = rest.len() <= self.source_left;
        let left = rest.len() - length;
        // The place after the last brace, or after the backslash of the macro that
        // the brace is from.
        let offset = if left < self.source_left {
            self.length - left
        } else {
            self.last_use + 1
        };
        self.expanded_toggles.push(UndefinedToggle {
            name: expand(name, macros),
            offset,
        });
        if is_source {
            self.source_toggles.push(UndefinedToggle {
                name: name.to_owned(),
                offset,
            });
        }
    }

    /// Where in the source the current place is, or the macro that it is from.
    fn offset(&self) -> usize {
        let left = self.pending.len() - self.at;
        if left > self.source_left {
            self.last_use
        } else {
            self.length - left
        }
    }

    fn copy(&mut self, length: usize) {
        self.out.push_str(&self.pending[self.at..self.at + length]);
        self.at += length;
    }

    /// Put the text of a macro in the place of its use, which is `length` bytes
    /// long without the arguments. If that is impossible, the rest stays as it is.
    fn replace(&mut self, definition: &Macro, length: usize, after_control_word: bool) -> bool {
        self.replacements += 1;
        let is_command = !self.pending[self.at..self.at + length].ends_with('}');
        let rest = &self.pending[self.at + length..];
        let Some((next, left)) = substitute(definition, rest, is_command) else {
            return false;
        };
        self.last_use = self.offset();
        self.source_left = self.source_left.min(left);
        if after_control_word && next.starts_with(char::is_alphabetic) {
            self.out.push(' ');
        }
        self.pending = next;
        self.at = 0;
        true
    }

    /// Put the value of a command in the place of its use, which is `length` bytes
    /// long. The value is never longer than that, and a number sign in it is text.
    fn replace_in_place(&mut self, mut value: String, length: usize, after_control_word: bool) {
        self.replacements += 1;
        let end = self.at + length;
        // Keep what follows from joining a control word at the end of the value.
        if value.chars().fold(Place::Text, Place::after) == Place::ControlWord
            && self.pending[end..].starts_with(char::is_alphanumeric)
        {
            value.push(' ');
        }
        if after_control_word && value.starts_with(char::is_alphabetic) {
            self.out.push(' ');
        }
        self.at = end - value.len();
        self.pending.replace_range(self.at..end, &value);
    }

    fn run(&mut self, known: &mut Known<'_>) -> String {
        let is_code = matches!(known, Known::Code(_));
        let mut unread = (!is_code).then_some(Unread::Math);
        let mut braces = 0_usize;
        let mut after_control_word = false;
        // Whether braces here belong to a command whose arguments are not read.
        let mut after_unknown = false;
        let mut endless = HashSet::new();
        while let Some(offset) = self.pending[self.at..].find(['\\', '%', '{', '}', '$', '#']) {
            let between = &self.pending[self.at..self.at + offset];
            after_control_word &= offset == 0;
            if unread == Some(Unread::Options) && between.contains(']') {
                unread = None;
                after_unknown = between.ends_with(']');
            } else if after_unknown && !between.trim_matches([' ', '\t']).is_empty() {
                after_unknown = false;
                let options = between.trim_start_matches([' ', '\t']);
                if options.starts_with('[') {
                    if !options.contains(']') {
                        unread = Some(Unread::Options);
                    } else if options.ends_with(']') {
                        after_unknown = true;
                    }
                }
            }
            self.copy(offset);
            let rest = &self.pending[self.at..];
            let mark = rest.as_bytes()[0];
            if mark == b'#' {
                after_control_word = false;
                after_unknown = false;
                let signs = rest.len() - rest.trim_start_matches('#').len();
                let is_parameter = rest[signs..].starts_with(|ch: char| ch.is_ascii_digit());
                // One that a macro leaves has no value.
                if is_code && is_parameter && self.pending.len() - self.at > self.source_left {
                    self.at += signs + 1;
                } else {
                    self.copy(signs);
                }
                continue;
            }
            if mark != b'\\' {
                after_control_word = false;
                let length = match mark {
                    b'%' => rest.find('\n').unwrap_or(rest.len()),
                    b'$' if rest.starts_with("$$") => 2,
                    _ => 1,
                };
                match mark {
                    b'{' => {
                        if let (Known::Code(macros), None) = (&mut *known, &unread) {
                            if after_unknown {
                                unread = Some(Unread::Argument(braces));
                            } else {
                                macros.groups.push(macros.replaced.len());
                            }
                        }
                        after_unknown = false;
                        braces += 1;
                    }
                    b'}' => {
                        braces = braces.saturating_sub(1);
                        after_unknown = unread == Some(Unread::Argument(braces));
                        if after_unknown {
                            unread = None;
                        } else if let (Known::Code(macros), None) = (&mut *known, &unread) {
                            macros.close_group();
                        }
                    }
                    b'$' if is_code => match unread {
                        None => unread = Some(Unread::Math),
                        Some(Unread::Math) => unread = None,
                        _ => {}
                    },
                    _ => {}
                }
                self.copy(length);
                continue;
            }
            after_unknown = false;
            if let (Known::Code(macros), None) = (&mut *known, &unread)
                && let Some(definition) = definition(rest)
            {
                let length = definition.length;
                if let Some(ignored) = macros.record(definition) {
                    self.ignored.push(Ignored {
                        offset: self.offset(),
                        ..ignored
                    });
                }
                self.copy(length);
                after_control_word = false;
                continue;
            }
            let Some((name, length)) = control(rest) else {
                self.copy(1);
                continue;
            };
            let environment = matches!(name, "begin" | "end")
                .then(|| environment_name(rest, length))
                .flatten();
            let can_replace =
                self.replacements < MAX_REPLACEMENTS && self.out.len() < MAX_EXPANDED_BYTES;
            let definition = match environment {
                _ if !can_replace => None,
                // Pandoc looks only for names without a star.
                Some((environment, _)) if environment.ends_with('*') => None,
                Some((environment, end)) => {
                    let key = if name == "begin" {
                        begin_name(environment)
                    } else {
                        end_name(environment)
                    };
                    known.get(&key).map(|definition| (definition, end))
                }
                None => known.get(name).map(|definition| (definition, length)),
            };
            if let Some((definition, length)) = definition {
                if !self.replace(&definition, length, after_control_word) {
                    break;
                }
                after_control_word &= self.pending.starts_with('\\');
                continue;
            }
            if can_replace
                && is_built_in(name)
                && let Some((value, end)) = built_in(name, rest, length)
            {
                if value.trim().is_empty() {
                    let joins = after_control_word
                        && value.is_empty()
                        && rest[end..].starts_with(char::is_alphabetic);
                    self.out.push_str(if joins { " " } else { &value });
                    self.at += end;
                    after_control_word &= value.is_empty() && !joins;
                } else {
                    self.replace_in_place(value, end, after_control_word);
                    after_control_word &= self.pending[self.at..].starts_with('\\');
                }
                continue;
            }
            let is_word = name.starts_with(char::is_alphabetic);
            if is_code {
                match (name, environment) {
                    ("begin", Some((environment, end))) if unread.is_none() => {
                        if VERBATIM_ENVIRONMENTS.contains(&environment) {
                            let close = format!("\\end{{{environment}}}");
                            if !endless.contains(&close) {
                                if let Some(text) = rest[end..].find(&close) {
                                    self.copy(end + text + close.len());
                                    after_control_word = false;
                                    continue;
                                }
                                endless.insert(close);
                            }
                        } else if is_math_environment(rest) {
                            unread = Some(Unread::MathEnvironment(environment.to_owned()));
                        }
                        if let (Known::Code(macros), None) = (&mut *known, &unread) {
                            macros.groups.push(macros.replaced.len());
                        }
                        self.copy(end);
                        after_control_word = false;
                        continue;
                    }
                    ("end", Some((environment, end))) => {
                        if unread == Some(Unread::MathEnvironment(environment.to_owned())) {
                            unread = None;
                        } else if let (Known::Code(macros), None) = (&mut *known, &unread) {
                            macros.close_group();
                        }
                        if environment == "document" && unread.is_none() {
                            unread = Some(Unread::Epilogue);
                        }
                        self.copy(end);
                        after_control_word = false;
                        continue;
                    }
                    ("(" | "[", _) if unread.is_none() => unread = Some(Unread::Math),
                    (")" | "]", _) if unread == Some(Unread::Math) => unread = None,
                    ("bgroup" | "egroup", _) if unread.is_none() => {
                        if let Known::Code(macros) = &mut *known {
                            if name == "bgroup" {
                                macros.groups.push(macros.replaced.len());
                            } else {
                                macros.close_group();
                            }
                        }
                    }
                    _ if unread.is_none() && is_word => {
                        if let Some(end) = verbatim_command(rest) {
                            self.copy(end);
                            after_control_word = false;
                            continue;
                        }
                        after_unknown = !reads_argument(name);
                        if name == "iftoggle"
                            && let Known::Code(macros) = &*known
                        {
                            self.record_toggle(macros);
                        }
                    }
                    _ => {}
                }
            }
            self.copy(length);
            after_control_word = is_word;
        }
        self.out.push_str(&self.pending[self.at..]);
        std::mem::take(&mut self.out)
    }
}

/// The name after `\begin` or `\end`, which takes `at` bytes, and where it ends.
fn environment_name(text: &str, at: usize) -> Option<(&str, usize)> {
    let start = skip_spaces(text, at);
    let name = text[start..].strip_prefix('{')?;
    let length = name.find(|ch: char| !ch.is_alphanumeric() && ch != '*')?;
    name[length..]
        .starts_with('}')
        .then_some((&name[..length], start + length + 2))
}

/// The arguments at the start of `text`, and where they end.
fn arguments(parameters: &Parameters, text: &str) -> Option<(Vec<String>, usize)> {
    let mut values = Vec::new();
    let mut at = 0;
    let mandatory = |at: &mut usize| {
        let (value, end) = argument(text, *at)?;
        *at = end;
        Some(value.to_owned())
    };
    match parameters {
        Parameters::Numbered(count, default) => {
            if let Some(default) = default {
                values.push(match option(text, at) {
                    Some((value, end)) => {
                        at = end;
                        value.to_owned()
                    }
                    None => default.clone(),
                });
            }
            while values.len() < *count {
                values.push(mandatory(&mut at)?);
            }
        }
        Parameters::Pattern(pattern) => {
            let mut from = 0;
            while from < pattern.len() {
                let rest = &pattern[from..];
                let is_parameter =
                    rest.starts_with('#') && rest[1..].starts_with(|ch: char| ch.is_ascii_digit());
                if !is_parameter {
                    let end = piece(pattern, from);
                    let literal = pattern[from..end].trim_end();
                    at += text[at..].starts_with(literal).then_some(literal.len())?;
                    if literal.len() < end - from {
                        at = skip_spaces(text, at);
                    }
                    from = end;
                    continue;
                }
                from += 2;
                let next = &pattern[from..];
                if next.is_empty() || next.starts_with('#') {
                    values.push(mandatory(&mut at)?);
                } else {
                    let delimiter = pattern[from..piece(pattern, from)].trim_end();
                    let end = delimiter_at(text, at, delimiter)?;
                    let value = &text[at..end];
                    values.push(without_braces(value));
                    at = end;
                }
            }
        }
        Parameters::Document(parameters) => {
            for parameter in parameters {
                let next = skip_ignored(text, at);
                values.push(match parameter {
                    Parameter::Mandatory => mandatory(&mut at)?,
                    Parameter::Verbatim if text[next..].starts_with('{') => mandatory(&mut at)?,
                    Parameter::Verbatim => {
                        let mark = text[next..].chars().next()?;
                        let start = next + mark.len_utf8();
                        let end = start + text[start..].find(mark)?;
                        at = end + mark.len_utf8();
                        text[start..end].to_owned()
                    }
                    Parameter::Unknown => return None,
                    Parameter::Delimited(open, close, default) => {
                        match group(&text[next..], *open, *close) {
                            Some(length) => {
                                at = next + length;
                                text[next + open.len_utf8()..at - close.len_utf8()].to_owned()
                            }
                            None => default.clone(),
                        }
                    }
                    Parameter::Mark(mark) if text[next..].starts_with(*mark) => {
                        at = next + mark.len_utf8();
                        "\\BooleanTrue ".to_owned()
                    }
                    Parameter::Mark(_) => "\\BooleanFalse ".to_owned(),
                    Parameter::Embellishment(mark, _) if text[next..].starts_with(*mark) => {
                        at = next + mark.len_utf8();
                        mandatory(&mut at)?
                    }
                    Parameter::Embellishment(_, default) => default.clone(),
                });
            }
        }
    }
    Some((values, at))
}

/// The end of the character or control sequence at `at` of a parameter text.
fn piece(pattern: &str, at: usize) -> usize {
    after_control(pattern, at)
        .unwrap_or_else(|| at + pattern[at..].chars().next().map_or(0, char::len_utf8))
}

/// The text without the braces of its groups, but with those inside them.
fn without_braces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut braces = 0_usize;
    let mut at = 0;
    while let Some(ch) = text[at..].chars().next() {
        let length = control(&text[at..]).map_or(ch.len_utf8(), |(_, length)| length);
        let is_outer = match ch {
            '{' => {
                braces += 1;
                braces == 1
            }
            '}' => {
                braces = braces.saturating_sub(1);
                braces == 0
            }
            _ => false,
        };
        if !is_outer {
            out.push_str(&text[at..at + length]);
        }
        at += length;
    }
    out
}

/// The first place of `delimiter` from `at` on that is outside braces.
fn delimiter_at(text: &str, mut at: usize, delimiter: &str) -> Option<usize> {
    let mut braces = 0_usize;
    while let Some(ch) = text[at..].chars().next() {
        if braces == 0 && text[at..].starts_with(delimiter) {
            return Some(at);
        }
        match ch {
            '{' => braces += 1,
            '}' => braces = braces.checked_sub(1)?,
            _ => {}
        }
        at += control(&text[at..]).map_or(ch.len_utf8(), |(_, length)| length);
    }
    None
}

/// What a place in TeX source comes after.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Place {
    Text,
    Backslash,
    ControlWord,
}

impl Place {
    fn after(self, ch: char) -> Self {
        match (self, ch) {
            (Self::Backslash | Self::ControlWord, ch) if ch.is_alphabetic() => Self::ControlWord,
            (Self::Text | Self::ControlWord, '\\') => Self::Backslash,
            _ => Self::Text,
        }
    }
}

/// The text of a macro and what follows its arguments in `text`, with the length
/// of the latter.
fn substitute(definition: &Macro, text: &str, is_command: bool) -> Option<(String, usize)> {
    let start = if is_command { skip_spaces(text, 0) } else { 0 };
    let (values, end) = arguments(&definition.parameters, &text[start..])?;
    let mut tail = &text[start + end..];
    // The spaces after its name belong to a macro without arguments, unless
    // nothing follows them.
    if end == 0 && tail.is_empty() {
        tail = text;
    }
    let pieces = || substitution_pieces(&definition.body, &values);
    let limit = MAX_EXPANDED_BYTES.checked_sub(tail.len())?;
    let mut bytes = 0_usize;
    let mut place = Place::Text;
    for piece in pieces() {
        if piece.len() > limit - bytes {
            return None;
        }
        place = piece.chars().fold(place, Place::after);
        bytes += piece.len();
    }
    // Keep what follows from joining a control word at the end of the body.
    let separate = place == Place::ControlWord && tail.starts_with(char::is_alphanumeric);
    let bytes = bytes + usize::from(separate);
    if bytes > limit || !crate::repetition::may_copy(bytes) {
        return None;
    }
    let mut out = String::with_capacity(bytes + tail.len());
    out.extend(pieces());
    if separate {
        out.push(' ');
    }
    out.push_str(tail);
    Some((out, tail.len()))
}

/// The body with its parameters replaced. A backslash or another number sign
/// before the number sign of a parameter makes it text, and a space keeps an
/// argument from joining a control word before it.
fn substitution_pieces<'a>(body: &'a str, values: &'a [String]) -> impl Iterator<Item = &'a str> {
    let mut at = 0;
    let mut place = Place::Text;
    let mut held = None;
    std::iter::from_fn(move || {
        if let Some(value) = held.take() {
            return Some(value);
        }
        let rest = &body[at..];
        let ch = rest.chars().next()?;
        let next = rest[ch.len_utf8()..].chars().next();
        let index = next
            .filter(|_| ch == '#')
            .and_then(|next| next.to_digit(10));
        let piece = if let Some(index) = index {
            at += 2;
            index
                .checked_sub(1)
                .and_then(|index| values.get(index as usize))
                .map_or("", String::as_str)
        } else {
            let is_pair = ch == '\\' || (ch == '#' && next == Some('#'));
            let pair = next.filter(|_| is_pair).map_or(0, char::len_utf8);
            let length = ch.len_utf8() + pair;
            at += length;
            &rest[..length]
        };
        let joins = index.is_some()
            && place == Place::ControlWord
            && piece.starts_with(char::is_alphanumeric);
        place = piece
            .chars()
            .fold(if joins { Place::Text } else { place }, Place::after);
        if joins {
            held = Some(piece);
            return Some(" ");
        }
        Some(piece)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repetition::CopyBudget;

    #[test]
    fn macro_expansion_checks_substituted_bytes_and_separator_before_copying() {
        let mut macros = Macros::default();
        expand_code(r"\newcommand{\loc}[1]{\relax#1\x}", &mut macros);
        let source = r"\loc{west}quay";
        let refused = CopyBudget::new(13);
        assert_eq!(refused.clone().within(|| expand(source, &macros)), source);
        assert!(refused.is_exceeded(), "both separators also use a byte");
        let accepted = CopyBudget::new(14);
        assert_eq!(
            accepted.clone().within(|| expand(source, &macros)),
            r"\relax west\x quay"
        );
        assert!(!accepted.is_exceeded());
    }

    #[test]
    fn toggles_are_told_of_in_the_source_and_after_expansion() {
        let mut macros = Macros::default();
        expand_code(r"\newcommand{\p}{q}", &mut macros);
        expand_code(r"\newcommand{\t}{\iftoggle{r}}", &mut macros);
        expand_code(r"\newcommand{\u}{\iftoggle{s}{y}{z}}", &mut macros);
        let mut told = |source: &str| -> Vec<(String, usize)> {
            let toggles = expand_code(source, &mut macros).toggles.into_iter();
            toggles.map(|toggle| (toggle.name, toggle.offset)).collect()
        };
        let expected = |toggles: &[(&str, usize)]| -> Vec<(String, usize)> {
            let toggles = toggles.iter();
            toggles.map(|(name, at)| ((*name).into(), *at)).collect()
        };
        assert_eq!(
            told(r"\textbf{\iftoggle{\p}{y}{z} \iftoggle{x}{y}{z} }"),
            expected(&[(r"\p", 27), ("x", 46), ("q", 27), ("x", 46)])
        );
        // Those of a macro are not in the source.
        assert_eq!(told(r"\t{y}{z} "), expected(&[("r", 8)]));
        assert_eq!(told(r"\u "), expected(&[("s", 1)]));
        // Nor is one in a branch, an unknown command or a formula read.
        assert_eq!(
            told(r"\iftoggle{x}{\iftoggle{y}{}{}}{}"),
            expected(&[("x", 32), ("x", 32)])
        );
        for source in [
            r"\foo{\iftoggle{x}{y}{z} }",
            r"\emph{$\iftoggle{x}{y}{z} $}",
            r"\iftoggle{x}{y} ",
        ] {
            assert_eq!(told(source), expected(&[]), "{source}");
        }
    }
}
