//! Why a formula cannot be read, in the form that Pandoc 3.14 gives it: the
//! line up to the mistake, a caret, what stands there and what could.
//!
//! The rules and the lists were measured from the warnings of the program.
use super::{End, Parser, is_style, text_commands};
use crate::native::quoted;

/// Space and the commands that leave nothing behind.
const IGNORED: &str = r#""%", "\\label", "\\tag", "\\nonumber", whitespace, "\\allowbreak""#;
/// The characters that are symbols by themselves.
const SYMBOLS: &str = r#""!", "'", "''", "'''", "''''", "*", "+", ",", "-", ".", "/", ":", ":=", ";", "<", "=", ">", "?", "@", "~""#;
/// What starts an item of a formula, after the backslash of a command.
const ITEMS: &str = r#""{", "\\operatorname", letter, digit, ".", "!", "'", "''", "'''", "''''", "*", "+", ",", "-", ".", "/", ":", ":=", ";", "<", "=", ">", "?", "@", "~", "_", "^", "'", "\\left", "\\lVert", "\\hyperref", "``", "''", "`", "~", "#;
/// The commands of text that are items of a formula too.
const TEXT_COMMANDS: &str = r#""\\ ", "\\\"", "\\#", "\\$", "\\%", "\\&", "\\'", "\\.", "\\=", "\\AA", "\\AE", "\\L", "\\O", "\\OE", "\\^", "\\_", "\\`", "\\aa", "\\ae", "\\c", "\\char", "\\l", "\\ldots", "\\o", "\\oe", "\\quad", "\\ss", "\\textasciicircum", "\\textasciitilde", "\\textbackslash", "\\u", "\\v", "\\{", "\\}", "\\~""#;
const ENVIRONMENTS: &[&str] = &[
    "Bmatrix",
    "Vmatrix",
    "align",
    "alignat",
    "aligned",
    "alignedat",
    "array",
    "bmatrix",
    "cases",
    "eqnarray",
    "equation",
    "flalign",
    "flaligned",
    "gather",
    "gathered",
    "matrix",
    "multline",
    "multlined",
    "pmatrix",
    "smallmatrix",
    "split",
    "vmatrix",
];

/// The caret stands no further right than this, and the line is cut to fit.
const MAX_CARET: usize = 19;
const MAX_LINE: usize = 40;
const TAB: usize = 8;

/// Why a formula cannot be read.
pub(super) enum Mistake {
    At(Place),
    /// In words of our own, where no rule of Pandoc is known.
    Other(String),
}

pub(super) struct Place {
    at: usize,
    /// Where the caret stands, if it is not at that character.
    caret: Option<usize>,
    found: Found,
    expected: Option<String>,
    /// Whether the cell around a `\left` group leaves the place as it is.
    settled: bool,
}

/// What is wrong at a place.
enum Found {
    /// The character there, or the end.
    Next,
    /// The same, in the quotes of the outermost level.
    NextOutside,
    Command(String),
    /// Pandoc says what it expects there and no more.
    Unnamed,
    /// `\\` where the formula is one line.
    LineBreak,
}

impl From<String> for Mistake {
    fn from(reason: String) -> Self {
        Self::Other(reason)
    }
}

impl From<&str> for Mistake {
    fn from(reason: &str) -> Self {
        Self::Other(reason.to_owned())
    }
}

impl Mistake {
    fn new(at: usize, found: Found, expected: Option<String>) -> Self {
        Self::At(Place {
            at,
            caret: None,
            found,
            expected,
            settled: false,
        })
    }

    /// A word that starts at `caret` and is not the one that must stand there
    /// from the character at `at` on.
    fn within_word(caret: usize, at: usize, expected: String) -> Self {
        Self::At(Place {
            at,
            caret: Some(caret),
            found: Found::Next,
            expected: Some(expected),
            settled: false,
        })
    }

    /// The character at a place, or the end, is not what could stand there.
    pub fn next(at: usize, expected: impl Into<Option<String>>) -> Self {
        Self::new(at, Found::Next, expected.into())
    }

    /// Pandoc returns to the start of an item in the later cells of a row.
    pub fn back_to(self, at: usize) -> Self {
        match self {
            Self::At(_) => Self::next(at, cell_end()),
            other => other,
        }
    }

    pub fn settled(mut self) -> Self {
        if let Self::At(place) = &mut self {
            place.settled = true;
        }
        self
    }

    pub fn is_settled(&self) -> bool {
        matches!(self, Self::At(Place { settled: true, .. }))
    }

    /// Whether this is about a command itself and not about what follows it.
    pub fn is_command(&self, name: &str) -> bool {
        matches!(self, Self::At(Place { found: Found::Command(command), .. }) if command == name)
    }

    /// What Pandoc adds where a unit of `siunitx` can stand.
    pub fn in_unit(mut self) -> Self {
        if let Self::At(Place {
            expected: Some(expected),
            ..
        }) = &mut self
        {
            expected.push_str("\nnot an siunit unit command");
        }
        self
    }

    /// A command as an argument is not named.
    pub fn without_command(mut self) -> Self {
        if let Self::At(place) = &mut self {
            place.found = Found::Next;
        }
        self
    }

    /// The text for the user. The place is one in `input`, where macros are
    /// replaced, but Pandoc shows a line of the source.
    pub fn report(self, input: &[char], source: &[char]) -> String {
        let place = match self {
            Self::At(place) => place,
            Self::Other(reason) => return reason,
        };
        let mut report = line_and_caret(input, source, place.caret.unwrap_or(place.at));
        let next = input.get(place.at);
        let found = match (place.found, next) {
            (Found::Unnamed, _) => None,
            (Found::LineBreak, _) => Some(r"'\n'".to_owned()),
            (Found::Command(name), _) => Some(format!("control sequence \\{name}")),
            (_, None) => Some("eof".to_owned()),
            (Found::NextOutside, Some(next)) => Some(format!("'{next}'")),
            (Found::Next, Some(next)) => Some(quoted(&next.to_string())),
        };
        if let Some(found) = found {
            report.push_str("unexpected ");
            report.push_str(&found);
            report.push('\n');
        }
        if let Some(expected) = place.expected {
            report.push_str("expecting ");
            report.push_str(&expected);
        }
        report.trim_end_matches('\n').to_owned()
    }
}

/// The line of a place with a caret below it. Space and comments at the start
/// do not count, but the line is taken from the whole source.
fn line_and_caret(input: &[char], source: &[char], at: usize) -> String {
    let start = after_comments(input, 0).min(at);
    let (mut line, mut column) = (0, 0);
    for character in &input[start..at.min(input.len())] {
        match character {
            '\n' => (line, column) = (line + 1, 0),
            '\t' => column += TAB - column % TAB,
            _ => column += 1,
        }
    }
    let caret = column.min(MAX_CARET);
    let line: String = source
        .split(|character| *character == '\n')
        .nth(line)
        .unwrap_or_default()
        .iter()
        .skip(column - caret)
        .take(MAX_LINE)
        .collect();
    format!("{line}\n{}^\n", " ".repeat(caret))
}

/// The place after any space and comments at `index`.
fn after_comments(input: &[char], mut index: usize) -> usize {
    while let Some(character) = input.get(index) {
        if *character == '%' {
            index += input[index..]
                .iter()
                .take_while(|character| **character != '\n')
                .count();
        } else if !character.is_whitespace() {
            break;
        } else {
            index += 1;
        }
    }
    index
}

/// The place after everything at `index` that leaves nothing in the output.
fn after_ignored(input: &[char], mut index: usize) -> usize {
    loop {
        index = after_comments(input, index);
        let rest = &input[index..];
        let command = |name: &str| {
            let length = name.chars().count();
            let is_there = rest.len() >= length
                && name.chars().eq(rest[..length].iter().copied())
                && !rest.get(length).is_some_and(char::is_ascii_alphabetic);
            is_there.then_some(length)
        };
        if let Some(length) = command("\\nonumber").or_else(|| command("\\allowbreak")) {
            index += length;
            continue;
        }
        let Some(name) = command("\\label").or_else(|| command("\\tag")) else {
            return index;
        };
        let star = usize::from(rest.get(name) == Some(&'*'));
        let brace = if star == 1 {
            index + name + 1
        } else {
            after_comments(input, index + name)
        };
        let Some(length) = input
            .get(brace)
            .filter(|character| **character == '{')
            .and_then(|_| input[brace..].iter().position(|next| *next == '}'))
        else {
            return index;
        };
        index = brace + length + 1;
    }
}

/// A mistake in a command at `at` that would leave nothing behind.
fn broken_ignored(input: &[char], at: usize) -> Option<Mistake> {
    let word: String = input
        .get(at..)?
        .strip_prefix(&['\\'])?
        .iter()
        .take_while(|character| character.is_ascii_alphabetic())
        .collect();
    let name = ["nonumber", "allowbreak", "label", "tag"]
        .into_iter()
        .find(|name| word.starts_with(name))?;
    let end = at + 1 + name.len();
    if word.len() > name.len() {
        let expected = format!("non-letter after \\{name}");
        return Some(Mistake::new(end, Found::Unnamed, Some(expected)));
    }
    if name == "tag" && input.get(end) == Some(&'*') && input.get(end + 1) != Some(&'{') {
        return Some(Mistake::next(end + 1, r#""{""#.to_owned()));
    }
    let brace = after_ignored(input, end);
    if input.get(brace) == Some(&'{') || name == "tag" && input.get(end) == Some(&'*') {
        let expected = r#"white space or "}""#.to_owned();
        return Some(Mistake::next(input.len(), expected));
    }
    let glued = if brace == end { "letter, " } else { "" };
    let expected = match name {
        "label" => format!(r#"{glued}{IGNORED} or "{{""#),
        "tag" => format!(r#"{glued}{IGNORED}, "*" or "{{""#),
        _ => return None,
    };
    Some(Mistake::next(brace, expected))
}

/// What can stand in the later cells of a row, by Pandoc's account.
fn cell_end() -> String {
    r#""&", "\\\\", "\\cr", white space or "\\end""#.to_owned()
}

/// What can stand where a command is not known.
fn ignored() -> String {
    or(IGNORED)
}

/// A list with its last comma as `or`.
fn or(list: &str) -> String {
    list.rsplit_once(", ").map_or_else(
        || list.to_owned(),
        |(list, last)| format!("{list} or {last}"),
    )
}

/// What stands before the place where a sequence stops.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) enum Before {
    /// The start of the sequence.
    #[default]
    Start,
    /// Space only.
    Space,
    /// Something that leaves no item, such as a label.
    Ignored,
    Items,
    /// `\over` or the like, and whether space follows it.
    Infix {
        has_space: bool,
    },
    /// Items after `\over` or the like.
    Denominator,
    /// The `\\` of the row before.
    Row,
    /// The same in an `array` or a `\substack`, also with space after it.
    ArrayRow,
    /// `\hline` or the like, or the length after `\\`, or other space.
    RowStart,
    /// A command such as `\hline` whose name can go on.
    RowCommand,
    /// A cell after the first of its row.
    LaterCell,
    /// `\displaystyle` or the like, and whether space follows it.
    Style {
        has_space: bool,
    },
}

/// What can stand in a sequence, where that was measured.
fn expected_in(end: End, before: Before) -> Option<String> {
    let mut items = format!(r#""\\", {ITEMS}{TEXT_COMMANDS}"#);
    if end == End::Operator {
        items = items.replacen(r#""\\operatorname", "#, "", 1);
    }
    if let Before::Style { has_space } = before {
        let items = late_backslash(&format!("{ITEMS}{TEXT_COMMANDS}"));
        return Some(if has_space {
            format!("{IGNORED}, {items}")
        } else {
            let items = items.replacen("letter, ", "", 1);
            format!("letter, {IGNORED}, {items}")
        });
    }
    let is_word = before == Before::Infix { has_space: false };
    let has_items = before != Before::Start && !is_word;
    let start = match before {
        Before::Start => format!("white space, {IGNORED}, "),
        Before::Space => format!("space, {IGNORED}, "),
        Before::Ignored => format!("{IGNORED}, "),
        Before::Infix { has_space: true } => "space, ".to_owned(),
        Before::Infix { has_space: false } => {
            items = items.replacen("letter, ", "", 1);
            "letter, white space, ".to_owned()
        }
        _ => String::new(),
    };
    let space = if has_items { "white space or " } else { "" };
    let close = |items: &str, close: &str| {
        if has_items {
            format!("{start}{items}, {space}{close}")
        } else {
            format!("{start}{items} or {close}")
        }
    };
    Some(match end {
        End::Input | End::Right | End::Norm => match before {
            Before::Start | Before::Space | Before::Ignored => {
                format!("{IGNORED}, {items} or end of input")
            }
            _ => format!("{start}{items} or end of input"),
        },
        End::Brace => close(&items, r#""}""#),
        End::Operator | End::Unit => match before {
            Before::Start => format!(r#"white space, {items} or "}}""#),
            Before::Space => format!(r#"space, {items}, white space or "}}""#),
            _ => close(&items, r#""}""#),
        },
        End::Dollar | End::Parenthesis | End::SquareBracket => {
            let close = end.command().unwrap_or(r#""$""#);
            match before {
                Before::Infix { .. } => format!("{start}{items} or {close}"),
                _ => format!("{items} or {close}"),
            }
        }
        End::Bracket => {
            let items = items.replacen(r#""\\", "#, r#""\\", "]", "#, 1);
            match before {
                Before::Start => {
                    let items = items.replacen(r#""~", "\\ ""#, r#""~" or "\\ ""#, 1);
                    format!("white space, {items}")
                }
                Before::Space => format!("space, {items} or white space"),
                _ => format!("{items} or white space"),
            }
        }
        End::Substack => {
            let items = format!(r#"{items}, "\\\\", "\\cr""#);
            match before {
                Before::ArrayRow => {
                    format!(r#"{IGNORED}, "[", {items}, white space or "}}""#)
                }
                Before::RowStart => format!(r#"{IGNORED}, {items}, white space or "}}""#),
                Before::RowCommand | Before::Denominator | Before::Infix { .. } => return None,
                _ => close(&items, r#""}""#),
            }
        }
        End::Equation => match before {
            Before::Items => {
                let items = items.replacen(r#""\\", "#, r#""\\", "\\\\", "\\cr", "#, 1);
                format!(r#"{items}, white space or "\\end""#)
            }
            Before::Denominator => {
                format!(r#""\\\\", "\\cr", {items}, white space or "\\end""#)
            }
            Before::Start | Before::Space | Before::Ignored => {
                let items = items
                    .replacen(r#""\\", "#, r#""\\end", "\\", "\\\\", "\\cr", "#, 1)
                    .replacen(r#""~", "\\ ""#, r#""~" or "\\ ""#, 1);
                format!("{IGNORED}, white space, {items}")
            }
            _ => return None,
        },
        End::Cell => {
            const ENDS: &str = r#""\\end", "\\\\", "\\cr", "#;
            // Space and labels at the start leave the list as it is.
            let is_start = matches!(before, Before::Start | Before::Space | Before::Ignored);
            let mut start = match before {
                Before::LaterCell => return Some(cell_end()),
                _ if is_start => format!("{IGNORED}, white space, \"\\\\hline\", "),
                Before::Row => format!(
                    "{}, \"\\\\hline\", ",
                    IGNORED.replacen(r#""%", "#, r#""%", "[", "#, 1)
                ),
                Before::ArrayRow => format!("{IGNORED}, \"[\", \"\\\\hline\", "),
                Before::RowStart => format!("{IGNORED}, \"\\\\hline\", "),
                Before::RowCommand => format!("letter, {IGNORED}, \"\\\\hline\", "),
                _ => start,
            };
            if before == Before::RowCommand {
                items = items.replacen("letter, ", "", 1);
            }
            let items = if is_word || before == Before::Denominator {
                start.push_str(ENDS);
                items
            } else {
                items.replacen(r#""\\", "#, &format!(r#""\\", {ENDS}"#), 1)
            };
            if has_items && !is_start {
                format!(r#"{start}{items}, "&" or white space"#)
            } else {
                format!(r#"{start}{items} or "&""#)
            }
        }
    })
}

/// Items in lists that name the backslash late, and end with the commands of
/// text as one.
fn late_backslash(items: &str) -> String {
    items
        .replacen(r#""\\hyperref""#, r#""\\", "\\hyperref""#, 1)
        .replacen(r#""~", "\\ ""#, r#""~" or "\\ ""#, 1)
}

/// The start of an argument and what it can be.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Argument {
    /// Of a command that takes any character.
    Token,
    /// A whole item: the script after `^` or `_`.
    Script,
    /// A whole item, after a command.
    Item,
    /// The same after `\mathbin` and its kind, which start another list.
    Classed,
}

impl Parser {
    /// A command that is unknown, or that cannot stand here.
    pub(super) fn unknown_command(&self) -> Mistake {
        let (name, end) = &self.command;
        self.command_mistake(name, *end, ignored())
    }

    fn command_mistake(&self, name: &str, end: usize, expected: String) -> Mistake {
        let at = after_ignored(&self.input, end);
        broken_ignored(&self.input, at)
            .unwrap_or_else(|| Mistake::new(at, Found::Command(name.to_owned()), Some(expected)))
    }

    /// The `\\` or `\cr` at the cursor in an environment of one line.
    pub(super) fn line_break(&self) -> Mistake {
        let length = if self.input.get(self.position + 1) == Some(&'c') {
            "\\cr".len()
        } else {
            "\\\\".len()
        };
        let at = after_ignored(&self.input, self.position + length);
        let rest = &self.input[at..];
        // A length belongs to the break.
        let end = rest.iter().position(|character| *character == ']');
        let (at, expected) = match (rest.first(), end) {
            (Some('['), Some(end)) => (after_ignored(&self.input, at + end + 1), ignored()),
            _ if length == 3 => (at, ignored()),
            _ => (at, format!(r#"{IGNORED} or "[""#)),
        };
        broken_ignored(&self.input, at)
            .unwrap_or_else(|| Mistake::new(at, Found::LineBreak, Some(expected)))
    }

    /// The command `\end` alone, or an unknown command as an argument.
    pub(super) fn after_command(&self, end: usize) -> Mistake {
        let at = after_ignored(&self.input, end);
        broken_ignored(&self.input, at).unwrap_or_else(|| Mistake::next(at, ignored()))
    }

    /// A comment or a label right after `\operatorname` and one character, where
    /// Pandoc takes nothing of the kind.
    pub(super) fn ignored_after_name(&self) -> Option<Mistake> {
        let spaces = self.input[self.position..]
            .iter()
            .take_while(|character| character.is_whitespace());
        let at = self.position + spaces.count();
        if self.input.get(at) == Some(&'%') {
            let expected = expected_in(End::Input, Before::Items);
            return Some(Mistake::new(at, Found::NextOutside, expected));
        }
        let word: String = self
            .input
            .get(at..)?
            .strip_prefix(&['\\'])?
            .iter()
            .take_while(|character| character.is_ascii_alphabetic())
            .collect();
        matches!(word.as_str(), "label" | "tag" | "nonumber" | "allowbreak")
            .then(|| self.command_mistake(&word, at + 1 + word.len(), ignored()))
    }

    /// A command at `start` that cannot be read, in a formula that ends with a
    /// command. Pandoc misses that one then.
    pub(super) fn instead_of_end(
        &self,
        start: usize,
        missing_end: &str,
        mistake: Mistake,
    ) -> Mistake {
        if mistake.is_settled() {
            return mistake;
        }
        let word: String = self.input[start + 1..].iter().take(5).collect();
        let is_root = word.starts_with("sqrt") && !word.ends_with(char::is_alphabetic);
        let content = if is_root || word == "sqrt" {
            after_ignored(&self.input, start + "\\sqrt".len())
        } else {
            start
        };
        // A root without its content is a symbol.
        let at = if self.input.get(content) == Some(&'\\') {
            content
        } else {
            start
        };
        Mistake::within_word(at, at + 1, missing_end.to_owned())
    }

    /// Nothing after `\displaystyle` or the like, which Pandoc refuses.
    pub(super) fn nothing_to_style(&self) -> Option<Mistake> {
        let start = self.command.1;
        let at = after_ignored(&self.input, start);
        if self
            .input
            .get(at)
            .is_none_or(|next| "}&$#\"".contains(*next))
        {
            let before = Before::Style {
                has_space: at > start,
            };
            return Some(Mistake::next(at, expected_in(End::Input, before)));
        }
        let rest = self.input[at..].strip_prefix(&['\\'])?;
        let name: String = match rest.first()? {
            letter if letter.is_ascii_alphabetic() => rest
                .iter()
                .take_while(|character| character.is_ascii_alphabetic())
                .collect(),
            mark => mark.to_string(),
        };
        let end = at + 1 + name.chars().count();
        match name.as_str() {
            "end" => Some(self.after_command(end)),
            "\\" | ")" | "]" | "cr" | "right" | "over" | "choose" | "atop" | "brace" | "brack" => {
                Some(self.command_mistake(&name, end, ignored()))
            }
            _ if is_style(&name) => Some(self.command_mistake(&name, end, ignored())),
            _ => None,
        }
    }

    /// A group at the cursor that is not there.
    pub(super) fn missing_group(&self) -> Mistake {
        Mistake::next(self.position, format!(r#"{IGNORED} or "{{""#))
    }

    /// Go on after all that leaves nothing in the output.
    pub(super) fn skip_ignored(&mut self) {
        self.position = after_ignored(&self.input, self.position);
    }

    /// An empty prefix of a range, which has just been read.
    pub(super) fn missing_prefix(&self) -> Mistake {
        let expected =
            format!(r#"{IGNORED}, "\\limits", "\\nolimits", "_", "^", "'", white space or "]""#);
        Mistake::next(after_ignored(&self.input, self.position), expected)
    }

    /// Nothing after the `\tothe` of a unit.
    pub(super) fn missing_exponent(&self) -> Mistake {
        let items =
            format!("{ITEMS}{TEXT_COMMANDS}").replacen(r#""~", "\\ ""#, r#""~" or "\\ ""#, 1);
        let is_glued = self.input[..self.position].ends_with(&['e']);
        let items = if is_glued {
            format!(
                r#"letter, {IGNORED}, "\\", {}"#,
                items.replacen("letter, ", "", 1)
            )
        } else {
            format!(r#"{IGNORED}, "\\", {items}"#)
        };
        Mistake::next(self.position, items)
    }

    /// Nothing that `\char` can name, after its name in a text.
    pub(super) fn missing_character(&self, name_end: usize) -> Mistake {
        let space = if self.position == name_end {
            "letter, white space"
        } else {
            "space"
        };
        Mistake::next(self.position, format!(r#"{space}, "{{" or "`""#))
    }

    /// The same after an accent on one character, which space can follow.
    pub(super) fn after_character(&self) -> Mistake {
        let at = after_comments(&self.input, self.position);
        let space = if at == self.position {
            "white space"
        } else {
            "space"
        };
        Mistake::next(at, space.to_owned())
    }

    /// Something at the cursor that needs the command before it to be there.
    /// It names the command, if nothing stands between the two.
    fn after_name(&self, expected: String) -> Mistake {
        let (name, end) = &self.command;
        let here = after_ignored(&self.input, self.position);
        if after_ignored(&self.input, *end) == here {
            self.command_mistake(name, *end, expected)
        } else {
            Mistake::next(here, expected)
        }
    }

    pub(super) fn missing_argument(&self, argument: Argument) -> Mistake {
        let items = format!("{ITEMS}{TEXT_COMMANDS}");
        match argument {
            Argument::Script => {
                let items = late_backslash(&items)
                    .replacen(r#""{", "\\operatorname""#, r#""\\operatorname", "{""#, 1)
                    .replacen(r#"digit, ".", "#, "digit, ", 1);
                Mistake::next(
                    after_ignored(&self.input, self.position),
                    format!("{IGNORED}, {items}"),
                )
            }
            Argument::Item => {
                let items = items.replacen(r#""~", "\\ ""#, r#""~" or "\\ ""#, 1);
                self.after_name(format!(r#"{IGNORED}, "\\", {items}"#))
            }
            Argument::Classed => {
                let items = late_backslash(&items).replacen(r#""\\operatorname", "#, "", 1);
                self.after_name(format!("{IGNORED}, {items}"))
            }
            Argument::Token => {
                let tokens = format!(r#"{SYMBOLS}, "\\" or "{{""#);
                let is_after_space = self.input[..self.position]
                    .last()
                    .is_some_and(|character| character.is_whitespace());
                let (name, end) = &self.command;
                let is_first = after_ignored(&self.input, *end) == self.position;
                let start = match self.after_character {
                    true if is_after_space => "space".to_owned(),
                    true => "white space".to_owned(),
                    false
                        if is_first
                            && matches!(name.as_str(), "xrightarrow" | "xleftarrow" | "surd") =>
                    {
                        format!(r#"{IGNORED}, "[""#)
                    }
                    false => IGNORED.to_owned(),
                };
                self.after_name(format!("{start}, {tokens}"))
            }
        }
    }

    /// Whether Pandoc reads a character that is an argument as no symbol. What
    /// can follow it is another list then.
    pub(super) fn is_plain_argument(character: char) -> bool {
        !"!'*+,-./:;<=>?@~".contains(character)
    }

    /// An argument that must stand in braces and does not.
    pub(super) fn missing_brace(&self) -> Mistake {
        let is_glued = self.command.1 == self.position;
        if self.command.0 == "tag" && self.input[self.position - 1] == '*' {
            return Mistake::next(self.position, r#""{""#.to_owned());
        }
        let expected = match self.command.0.as_str() {
            "label" if is_glued => format!(r#"letter, {IGNORED} or "{{""#),
            "tag" if is_glued => format!(r#"letter, {IGNORED}, "*" or "{{""#),
            "hyperref" if is_glued => format!(r#"letter, {IGNORED}, "[" or "{{""#),
            "genfrac" => format!(r#"{IGNORED}, "{{", {SYMBOLS} or "\\""#),
            "SI" | "qty" | "num" | "ang" | "numlist" | "numrange" | "SIrange" | "qtyrange" => {
                format!(r#"{IGNORED}, "[" or "{{""#)
            }
            "si" | "unit" => format!(r#"{IGNORED}, "\\" or "{{""#),
            "text" | "mbox" | "textrm" | "textbf" | "textit" | "texttt" | "textsf" => {
                format!(r#"{IGNORED}, "{{", {TEXT_COMMANDS} or "\\""#)
            }
            _ => format!(r#"{IGNORED} or "{{""#),
        };
        let mistake = self.after_name(expected);
        match self.command.0.as_str() {
            "label" | "tag" | "hyperref" => mistake.without_command(),
            _ => mistake,
        }
    }

    /// Nothing after `\operatorname` or `\mathop`.
    pub(super) fn missing_operator_name(&self) -> Mistake {
        if self.command.0 == "mathop" {
            return self.missing_argument(Argument::Classed);
        }
        let has_star = self.input[..self.position].last() == Some(&'*');
        let expected = if has_star {
            format!(r#"white space, {SYMBOLS}, "\\" or "{{""#)
        } else if self.command.1 < self.position {
            format!(r#"{IGNORED}, "*", {SYMBOLS}, "\\" or "{{""#)
        } else {
            format!(r#"letter, {IGNORED}, "*", {SYMBOLS}, "\\" or "{{""#)
        };
        Mistake::next(self.position, expected)
    }

    /// The end of the formula in an argument that is not a formula.
    pub(super) fn unclosed_argument(&self, start: usize) -> Mistake {
        let expected = match self.command.0.as_str() {
            "label" | "tag" => Some(r#"white space or "}""#.to_owned()),
            "color" | "alignat" if start == self.position => expected_in(End::Brace, Before::Start),
            "color" | "alignat" => expected_in(End::Brace, Before::Items),
            _ => None,
        };
        Mistake::next(self.position, expected)
    }

    /// A character that cannot stand in a sequence, or a missing end of it.
    pub(super) fn unexpected_in(&self, end: End, before: Before) -> Mistake {
        let found = match end {
            _ if matches!(before, Before::Style { .. }) => Found::Next,
            End::Input | End::Right | End::Norm => Found::NextOutside,
            _ => Found::Next,
        };
        Mistake::new(self.position, found, expected_in(end, before))
    }

    /// Anything but a delimiter after `\left`, `\right` or `\big`.
    pub(super) fn missing_delimiter(&self) -> Mistake {
        let expected = match self.command.0.as_str() {
            "left" | "right" => format!(r#"{IGNORED}, "\\", ".", "<" or ">""#),
            "middle" => return self.unknown_command(),
            "genfrac" => match after_ignored(&self.input, self.command.1) == self.position {
                true => format!(r#"{IGNORED}, "{{", "\\" or {SYMBOLS}"#),
                false => format!(r#"{IGNORED}, "{{", {SYMBOLS} or "\\""#),
            },
            _ => format!(r#"{IGNORED}, "\\" or {SYMBOLS}"#),
        };
        let mistake = self.after_name(expected);
        // `\right` was read by the group that it ends.
        match self.command.0.as_str() {
            "right" => mistake.without_command(),
            _ => mistake,
        }
    }

    /// A name at the cursor that is not one of an environment.
    pub(super) fn unknown_environment(&self) -> Option<Mistake> {
        let start = after_comments(&self.input, self.position);
        let rest = &self.input[start..];
        let starts = |name: &&&str| name.chars().zip(rest).all(|(a, b)| a == *b);
        let known = ENVIRONMENTS
            .iter()
            .filter(|name| name.len() <= rest.len())
            .filter(starts)
            .max_by_key(|name| name.len());
        let is_whole = known.is_some_and(|name| name.len() == rest.len());
        let is_part = |name: &&str| name.len() > rest.len() && starts(&name);
        if !rest.is_empty() && !is_whole && ENVIRONMENTS.iter().any(is_part) {
            return Some(Mistake::next(self.input.len(), None));
        }
        if let Some(name) = known {
            return self.unclosed_name(start + name.len());
        }
        let space = if start == self.position {
            "white space"
        } else {
            "space"
        };
        let names: Vec<_> = ENVIRONMENTS.iter().map(|name| quoted(name)).collect();
        let expected = format!("{space} or {}", names.join(", "));
        Some(Mistake::next(start, expected))
    }

    /// Anything but a brace after the name of an environment that ends at `end`.
    fn unclosed_name(&self, end: usize) -> Option<Mistake> {
        let end = end + usize::from(self.input.get(end) == Some(&'*'));
        let close = after_comments(&self.input, end);
        (self.input.get(close) != Some(&'}')).then(|| {
            let has_star = self.input[end - 1] == '*';
            let expected = match (close == end, has_star) {
                (true, false) => Some(r#""*", white space or "}""#.to_owned()),
                (false, false) => Some(r#"space or "}""#.to_owned()),
                (_, true) => None,
            };
            Mistake::next(close, expected)
        })
    }

    /// An environment whose `\end` is at the cursor and does not fit.
    pub(super) fn wrong_end(&self, name: &str) -> Option<Mistake> {
        let command_end = self.position + "\\end".len();
        let brace = after_ignored(&self.input, command_end);
        if self.input.get(brace) != Some(&'{') {
            let glued = if brace == command_end { "letter, " } else { "" };
            let expected = format!(r#"{glued}{IGNORED} or "{{""#);
            return Some(Mistake::next(brace, expected));
        }
        let start = after_comments(&self.input, brace + 1);
        let name = name.strip_suffix('*').unwrap_or(name);
        let rest = &self.input[start..];
        let common = name.chars().zip(rest).take_while(|(a, b)| a == *b).count();
        if common == name.chars().count() {
            return self.unclosed_name(start + common);
        }
        let expected = match common {
            0 if start == brace + 1 => format!("white space or {}", quoted(name)),
            0 => format!("space or {}", quoted(name)),
            _ => quoted(name),
        };
        Some(Mistake::within_word(start, start + common, expected))
    }

    /// A length in braces that starts at `start` and has no unit, or one that
    /// is unknown. A whole number is all that `\mspace` takes.
    pub(super) fn wrong_length(&self, start: usize) -> Mistake {
        let is_whole = self.command.0 == "mspace";
        let units: &[&str] = if is_whole {
            &["mu"]
        } else {
            &["em", "pt", "in", "cm"]
        };
        let at = |index: usize| self.input.get(index).copied();
        let digits = |mut index: usize| {
            while at(index).is_some_and(|character| character.is_ascii_digit()) {
                index += 1;
            }
            index
        };
        let first = after_comments(&self.input, start);
        let number = first + usize::from(!is_whole && at(first) == Some('-'));
        let mut end = digits(number);
        let has_digits = end > number;
        let has_point = !is_whole && at(end) == Some('.');
        if has_point {
            let decimals = end + 1;
            end = digits(decimals);
            if end == decimals {
                return Mistake::next(end, "digit".to_owned());
            }
        }
        let unit = units.iter().find(|unit| unit.chars().next() == at(end));
        if let Some(unit) = unit.filter(|_| !is_whole || has_digits) {
            if unit.chars().nth(1) != at(end + 1) {
                return Mistake::within_word(end, end + 1, quoted(unit));
            }
            let close = after_comments(&self.input, end + 2);
            let expected = (close == end + 2).then(|| format!(r#"{IGNORED}, white space or "}}""#));
            return Mistake::next(close, expected);
        }
        Mistake::next(
            end,
            (first == start || end > first).then(|| {
                match (is_whole, end > first) {
                    (true, false) => "white space or digit",
                    (true, true) => r#"digit or "mu""#,
                    (false, false) => r#"white space, "-", digit, ".", "em", "pt", "in" or "cm""#,
                    (false, true) if has_point => r#"digit, "em", "pt", "in" or "cm""#,
                    (false, true) => r#"digit, ".", "em", "pt", "in" or "cm""#,
                }
                .to_owned()
            }),
        )
    }

    /// A command that text does not know. `at` is the place after its backslash.
    pub(super) fn unknown_in_text(&self, at: usize, is_in_braces: bool) -> Mistake {
        let name: String = self.input[at..]
            .iter()
            .take_while(|character| character.is_ascii_alphabetic())
            .collect();
        // Pandoc reads a command that it knows and stops at the next letter.
        let known = (1..name.len()).rev().find(|length| {
            let start = &name[..*length];
            text_commands::letter(start).is_some() || text_commands::is_accent(start)
        });
        if let Some(length) = known {
            return Mistake::new(at + length, Found::Unnamed, Some("text".to_owned()));
        }
        if at + name.len() == self.input.len() && text_commands::has_longer_name(&name) {
            return Mistake::next(self.input.len(), "text".to_owned());
        }
        let start = if is_in_braces && at == self.input.len() {
            "text, "
        } else {
            ""
        };
        Mistake::next(at, format!(r#"{start}" ", "!", ",", ":", ";" or ">""#))
    }

    /// The end of the formula in the braces of `\text`. `first` is what can go on
    /// after a command that starts the words there.
    pub(super) fn unclosed_text(&self, first: Option<&str>, has_words: bool) -> Mistake {
        let start = match first {
            Some(first) => format!(r#"{first}, "{{", text, "}}", "\\""#),
            None if has_words => r#"text, "}", "\\", "{""#.to_owned(),
            None => r#""}", text, "\\", "{""#.to_owned(),
        };
        let expected = format!(r#"{start}, "$", "$$", "\\(" or "\\[""#);
        Mistake::next(self.input.len(), expected)
    }

    /// The columns of an array that are not there.
    pub(super) fn missing_columns(&self) -> Mistake {
        let at = after_comments(&self.input, self.position);
        let expected = (at == self.position).then(|| format!(r#"{IGNORED}, white space or "{{""#));
        Mistake::next(at, expected)
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse;
    use crate::linear_time::assert_linear;
    use std::time::Duration;

    #[test]
    fn finding_a_mistake_takes_linear_time() {
        type Shape = (&'static str, fn(usize) -> String);
        let shapes: [Shape; 5] = [
            ("roots", |size| r"\sqrt".repeat(size) + r"\foo"),
            ("cells", |size| {
                r"\begin{matrix}".to_owned() + &"a&".repeat(size) + r"\foo\end{matrix}"
            }),
            ("formulas in text", |size| {
                r"\text{".to_owned() + &"$a$".repeat(size) + r"\foo}"
            }),
            ("labels", |size| {
                r"\foo".to_owned() + &r"\label{a}".repeat(size)
            }),
            ("rows", |size| {
                r"\begin{matrix}".to_owned() + &r"a\\[1pt]".repeat(size) + r"\\[1pt"
            }),
        ];
        for (name, shape) in shapes {
            assert_linear(name, 100_000, Duration::from_secs(5), |size| {
                assert!(parse(&shape(size)).is_err(), "{name}");
            });
        }
    }

    #[test]
    fn a_style_before_many_spaces_and_groups_takes_linear_time() {
        type Shape = (&'static str, fn(usize) -> String);
        let shapes: [Shape; 2] = [
            ("groups", |size| {
                r"\displaystyle".to_owned() + &" ".repeat(size) + &"{}".repeat(size)
            }),
            ("rows", |size| {
                r"\begin{matrix}\displaystyle".to_owned()
                    + &" ".repeat(size)
                    + &r"a\\".repeat(size)
                    + r"\end{matrix}"
            }),
        ];
        for (name, shape) in shapes {
            assert_linear(name, 50_000, Duration::from_secs(5), |size| {
                assert!(parse(&shape(size)).is_ok(), "{name}");
            });
        }
    }

    #[test]
    fn a_mistake_after_a_macro_stands_in_the_replaced_text() {
        let mistake = parse(r"\newcommand{\a}{x}\a}").unwrap_err();
        assert!(
            mistake.starts_with("\\newcommand{\\a}{x}\\a}\n   ^\nunexpected '}'\nexpecting "),
            "{mistake}"
        );
    }

    /// Every caret and every list is that of Pandoc 3.14.
    #[test]
    fn a_mistake_is_the_first_that_pandoc_finds() {
        for (source, expected) in [
            (r"\num{1e-a}", "        ^\nunexpected \"a\""),
            (r"\num{1(2}", "        ^\nunexpected \"}\"\nexpecting \")\""),
            (
                "\\num{1\ta}",
                "        ^\nunexpected \"a\"\nexpecting space or \"}\"",
            ),
            (
                r"\ang{1;a}",
                "       ^\nunexpected \"a\"\nexpecting white space, \";\" or \"}\"",
            ),
            (
                r"\foo\nonumberx",
                "             ^\nexpecting non-letter after \\nonumber",
            ),
            (
                r"\text{\(a\foo\)}",
                "         ^\nunexpected \"f\"\nexpecting \"\\\\)\"",
            ),
            (
                r"\begin{array}{@c}\foo",
                "               ^\nunexpected \"c\"\nexpecting \"{\"",
            ),
        ] {
            let mistake = parse(source).unwrap_err();
            assert_eq!(mistake, format!("{source}\n{expected}"));
        }
    }
}
