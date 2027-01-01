//! Parser for the math subset of TeX.
mod columns;
mod macros;
mod mistake;
mod siunitx;
mod text;

use super::{
    Array, Class, ColumnAlignment, Expr, FractionKind, Limits, MAX_DEPTH, MAX_SOURCE_BYTES,
    OVERBAR, Strike, Style, classes, mathml,
    symbols::{CHARACTERS, COMMANDS, Meaning},
    text_commands, unicode_math,
};
use crate::tiki::identifiers::is_letter;
use mistake::{Argument, Before, Mistake};
use std::collections::{BTreeSet, HashMap};

type Parsed<T> = Result<T, Mistake>;

const MAX_MACRO_EXPANSIONS: usize = 1_000;

pub(super) fn parse(source: &str) -> Result<Expr, String> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err("TeX source exceeds the math conversion size limit".into());
    }
    let source: Vec<char> = source.chars().collect();
    let mut strict = Parser {
        input: macros::replaced(&source).unwrap_or_else(|| source.clone()),
        is_strict: true,
        ..Parser::default()
    };
    let mistake = match strict.sequence(End::Input) {
        Ok(sequence) => return Ok(Expr::from_sequence(sequence)),
        Err(mistake) => mistake,
    };
    // Pandoc refuses the formula. A formula that can be read all the same is
    // better than its source.
    let mut lenient = Parser {
        input: source.clone(),
        ..Parser::default()
    };
    if let Ok(sequence) = lenient.sequence(End::Input) {
        return Ok(Expr::from_sequence(sequence));
    }
    Err(mistake.report(&strict.input, &source))
}

struct Macro {
    name: String,
    parameters: usize,
    body: Vec<char>,
}

#[derive(Default)]
struct Parser {
    input: Vec<char>,
    /// Whether to refuse what Pandoc refuses, also where it can be read.
    is_strict: bool,
    position: usize,
    depth: usize,
    expansions: usize,
    macros: Vec<Macro>,
    /// The places of each name in `macros`. The last one counts.
    macro_places: HashMap<String, Vec<usize>>,
    /// Where each expansion was put into the input, and its length.
    insertions: Vec<(usize, usize)>,
    /// How much input follows each `\lVert` that is known to have no `\rVert`.
    /// Expanding a macro moves positions, but not these distances.
    open_norms: BTreeSet<(usize, usize)>,
    /// Whether the unit of a range is being read.
    in_range_unit: bool,
    /// Whether a formula in the text of a formula is being read.
    in_text: bool,
    /// The groups that are open in the texts around the cursor.
    text_groups: usize,
    /// Whether the innermost formula in a text ends with a command, as in
    /// `\(a\)`.
    ends_with_command: bool,
    /// What Pandoc misses if the next item is a command that it cannot read.
    missing_end: Option<&'static str>,
    /// The command whose arguments are read and the place after its name.
    command: (String, usize),
    /// Whether the last argument was one character that is no symbol.
    after_character: bool,
    /// Whether that character is one that a formula reserves, such as `&`.
    after_reserved: bool,
    /// Where the name of the last argument ends, if that is a command that
    /// Pandoc does not take as an argument.
    compound_end: Option<usize>,
    /// What stands before the next sequence.
    opening: Before,
    /// What stood before the end of the last sequence.
    before_end: Before,
    /// Whether the next item stands in a cell after the first of its row.
    in_later_cell: bool,
}

/// The name of `\over` or the like, what stands over it and where it ends.
type Infix = (String, Vec<Expr>, usize);

/// Where a sequence stops. The terminator itself is left for the caller.
#[derive(Clone, Copy, Eq, PartialEq)]
enum End {
    Input,
    Brace,
    /// A brace too, in an argument that knows the units of `siunitx`.
    Unit,
    /// A brace too, after `\operatorname`.
    Operator,
    /// The end of an optional argument.
    Bracket,
    Right,
    Cell,
    /// Like a cell, in an `equation`.
    Equation,
    /// Like a cell, in a `\substack`, which ends with a brace.
    Substack,
    Dollar,
    /// The `\)` after a formula in a text.
    Parenthesis,
    /// The `\]` after one.
    SquareBracket,
    Norm,
}

impl End {
    fn is_brace(self) -> bool {
        matches!(self, Self::Brace | Self::Unit | Self::Operator)
    }

    fn is_cell(self) -> bool {
        matches!(self, Self::Cell | Self::Equation | Self::Substack)
    }

    /// The command that ends a formula in a text, as Pandoc writes it.
    fn command(self) -> Option<&'static str> {
        match self {
            Self::Parenthesis => Some(r#""\\)""#),
            Self::SquareBracket => Some(r#""\\]""#),
            _ => None,
        }
    }
}

fn is_style(name: &str) -> bool {
    matches!(
        name,
        "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle"
    )
}

/// Whether Pandoc refuses a command as an argument without braces.
fn is_refused_argument(name: &str) -> bool {
    match name {
        "not" | "label" | "tag" | "nonumber" | "allowbreak" => false,
        "enspace" | "lVert" | "rVert" | "lvert" | "rvert" | "{" => true,
        "ldots" | "quad" => false,
        _ => is_compound(name) || text_commands::letter(name).is_some(),
    }
}

/// Whether a command is more than a symbol, a space or an accent. Pandoc takes
/// no such command as an argument without braces.
fn is_compound(name: &str) -> bool {
    meaning(name).is_none() && accent(name).is_none() && space(name).is_none() && name != "sqrt"
}

/// A character that no sequence holds.
fn is_reserved(character: char) -> bool {
    matches!(character, '}' | '&' | '$' | '#' | '"')
}

/// What a braced group or token stands for before scripts are attached.
struct Nucleus {
    expression: Expr,
    limits: Option<Limits>,
}

impl Nucleus {
    fn plain(expression: Expr) -> Self {
        Self {
            expression,
            limits: None,
        }
    }
}

/// The upright text of an operator's name, if it is no more than text.
fn operator_name(expression: &Expr) -> Option<String> {
    let all = |content: &[Expr]| content.iter().map(operator_name).collect();
    match expression {
        Expr::Number(text)
        | Expr::Identifier(text)
        | Expr::Function(text)
        | Expr::Symbol(_, text) => Some(text.clone()),
        Expr::Text(style, text) => Some(mathml::restyle(*style, text)),
        Expr::Space(width) => Some(
            match width {
                ..0 => "\u{200a}",
                0..200 => "\u{2006}",
                200..240 => "\u{a0}",
                240..300 => "\u{2005}",
                1000 => "\u{200a}\u{2001}",
                2000 => "\u{200a}\u{2001}\u{2001}",
                _ => return None,
            }
            .to_owned(),
        ),
        Expr::Group(content) => all(content),
        Expr::Styled(style, content) => Some(mathml::restyle(*style, &all(content)?)),
        _ => None,
    }
}

fn accent(name: &str) -> Option<(bool, &'static str)> {
    Some(match name {
        "acute" => (true, "\u{301}"),
        "grave" => (true, "\u{300}"),
        "breve" => (true, "\u{306}"),
        "check" => (true, "\u{30c}"),
        "dot" | "Dot" => (true, "\u{307}"),
        "ddot" => (true, "\u{308}"),
        "dddot" => (true, "\u{20db}"),
        "ddddot" => (true, "\u{20dc}"),
        "mathring" | "ocirc" => (true, "\u{30a}"),
        "vec" | "Vec" | "overrightarrow" => (true, "→"),
        "overleftarrow" => (true, "\u{20d6}"),
        "overleftrightarrow" => (true, "\u{20e1}"),
        "underleftarrow" => (true, "\u{20ee}"),
        "underrightarrow" => (true, "\u{20ef}"),
        "hat" | "widehat" => (true, "\u{302}"),
        "tilde" | "widetilde" => (true, "\u{303}"),
        "utilde" | "wideutilde" => (true, "\u{330}"),
        "bar" => (true, "\u{203e}"),
        "overline" => (true, "¯"),
        "overbar" => (true, OVERBAR),
        "underline" => (false, "_"),
        "overbrace" => (true, "⏞"),
        "underbrace" => (false, "⏟"),
        "overbracket" => (true, "⎴"),
        "underbracket" => (false, "⎵"),
        "overparen" => (true, "⏜"),
        "underparen" => (false, "⏝"),
        "annuity" => (true, "\u{20e7}"),
        "asteraccent" => (true, "\u{20f0}"),
        "candra" => (true, "\u{310}"),
        "droang" => (true, "\u{31a}"),
        "enclosecircle" => (true, "\u{20dd}"),
        "enclosediamond" => (true, "\u{20df}"),
        "enclosesquare" => (true, "\u{20de}"),
        "enclosetriangle" => (true, "\u{20e4}"),
        "leftharpoonaccent" => (true, "\u{20d0}"),
        "ocommatopright" => (true, "\u{315}"),
        "oturnedcomma" => (true, "\u{312}"),
        "ovhook" => (true, "\u{309}"),
        "rightharpoonaccent" => (true, "\u{20d1}"),
        "threeunderdot" => (true, "\u{20e8}"),
        "underleftharpoondown" => (true, "\u{20ed}"),
        "underrightharpoondown" => (true, "\u{20ec}"),
        "vertoverlay" => (true, "\u{20d2}"),
        "widebridgeabove" => (true, "\u{20e9}"),
        _ => return None,
    })
}

fn math_style(name: &str) -> Option<Style> {
    Some(match name {
        "mathrm" | "mathup" => Style::Normal,
        "mathbf" | "mathbfup" | "boldsymbol" | "bm" | "pmb" | "mathbold" | "symbf" => Style::Bold,
        "mathit" => Style::Italic,
        "mathbfit" => Style::BoldItalic,
        "mathtt" => Style::Monospace,
        "mathsf" | "mathsfup" => Style::SansSerif,
        "mathbb" | "mathds" => Style::DoubleStruck,
        "mathcal" | "mathscr" => Style::Script,
        "mathfrak" => Style::Fraktur,
        "mathbfcal" | "mathbfscr" => Style::BoldScript,
        "mathbffrak" => Style::BoldFraktur,
        "mathbfsfup" => Style::BoldSansSerif,
        "mathsfit" => Style::SansSerifItalic,
        "mathbfsfit" => Style::SansSerifBoldItalic,
        _ => return None,
    })
}

fn text_style(name: &str) -> Option<Style> {
    Some(match name {
        "text" | "mbox" | "textrm" => Style::Normal,
        "textbf" => Style::Bold,
        "textit" => Style::Italic,
        "texttt" => Style::Monospace,
        "textsf" => Style::SansSerif,
        _ => return None,
    })
}

fn space(name: &str) -> Option<i32> {
    Some(match name {
        "," | "thinspace" => 167,
        ":" | ">" | " " | "\n" => 222,
        ";" | "thickspace" => 278,
        "!" | "negthinspace" => -167,
        "negmedspace" => -222,
        "negthickspace" => -278,
        "enspace" => 500,
        "quad" => 1000,
        "qquad" => 2000,
        _ => return None,
    })
}

fn scale(name: &str) -> Option<u16> {
    let size = name
        .strip_suffix(['l', 'r'])
        .filter(|size| size.ends_with('g'))
        .unwrap_or(name);
    Some(match size {
        "big" => 120,
        "Big" => 180,
        "bigg" => 240,
        "Bigg" => 300,
        _ => return None,
    })
}

/// A relation with a slash through it: precomposed where Pandoc knows such a
/// character, otherwise overlaid.
fn negated(symbol: &str) -> String {
    const PAIRS: &[(&str, &str)] = &[
        ("=", "≠"),
        ("<", "≮"),
        (">", "≯"),
        ("∈", "∉"),
        ("∋", "∌"),
        ("⊂", "⊄"),
        ("⊃", "⊅"),
        ("⊆", "⊈"),
        ("⊇", "⊉"),
        ("≃", "≄"),
        ("≅", "≆"),
        ("≈", "≉"),
        ("≡", "≢"),
        ("≤", "≰"),
        ("≥", "≱"),
        ("≺", "⊀"),
        ("≻", "⊁"),
        ("∥", "∦"),
        ("≲", "≴"),
        ("≳", "≵"),
        ("≼", "⋠"),
        ("≽", "⋡"),
        ("⊑", "⋢"),
        ("⊒", "⋣"),
    ];
    PAIRS
        .iter()
        .find_map(|(plain, struck)| (*plain == symbol).then(|| (*struck).to_owned()))
        .unwrap_or_else(|| format!("{symbol}\u{338}"))
}

/// An expression with a slash over it.
fn struck(base: Box<Expr>) -> Expr {
    Expr::Accent {
        above: true,
        mark: "\u{338}".into(),
        base,
    }
}

fn meaning(name: &str) -> Option<(&'static str, Meaning)> {
    [COMMANDS, unicode_math::COMMANDS]
        .iter()
        .find_map(|commands| {
            let index = commands.binary_search_by(|(command, _, _)| command.cmp(&name));
            let (_, text, meaning) = commands[index.ok()?];
            Some((text, meaning))
        })
}

fn is_of_unicode_math(name: &str) -> bool {
    unicode_math::COMMANDS
        .binary_search_by(|(command, _, _)| command.cmp(&name))
        .is_ok()
}

fn nucleus(text: &str, meaning: Meaning) -> Nucleus {
    let text = text.to_owned();
    let (expression, limits) = match meaning {
        Meaning::Letter => (Expr::Identifier(text), None),
        Meaning::Text => (Expr::Text(Style::Normal, text), None),
        Meaning::Symbol(class) => (Expr::Symbol(class, text), None),
        Meaning::LimitOperator => (Expr::Symbol(Class::Operator, text), Some(Limits::Movable)),
        Meaning::Function => (Expr::Function(text), None),
        Meaning::LimitFunction => (Expr::Function(text), Some(Limits::Movable)),
    };
    Nucleus { expression, limits }
}

/// The limits of an operator that stands in braces, or that another command
/// returned.
fn usual_limits(expression: &Expr) -> Option<Limits> {
    let (text, meaning) = match expression {
        Expr::Symbol(Class::Operator, text) => (text, Meaning::LimitOperator),
        Expr::Function(text) => (text, Meaning::LimitFunction),
        _ => return None,
    };
    COMMANDS
        .iter()
        .chain(unicode_math::COMMANDS)
        .any(|(_, symbol, known)| *known == meaning && symbol == text)
        .then_some(Limits::Movable)
}

/// A binary operator with nothing to join acts as an ordinary symbol.
fn settle_binary_operators(sequence: &mut [Expr]) {
    let mut joins = false;
    for index in 0..sequence.len() {
        let next_blocks = matches!(
            sequence.get(index + 1),
            Some(Expr::Symbol(
                Class::Relation | Class::Close | Class::Punctuation,
                _
            ))
        );
        if let Expr::Symbol(class @ Class::Binary, _) = &mut sequence[index]
            && (!joins || next_blocks)
        {
            *class = Class::Ordinary;
        }
        joins = !matches!(
            sequence[index],
            Expr::Symbol(
                Class::Binary
                    | Class::Relation
                    | Class::Operator
                    | Class::Open
                    | Class::Punctuation,
                _
            )
        );
    }
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.input.get(self.position).copied()
    }

    fn next(&mut self) -> Option<char> {
        let character = self.peek()?;
        self.position += 1;
        Some(character)
    }

    fn skip_space(&mut self) {
        while let Some(character) = self.peek() {
            if character.is_whitespace() {
                self.position += 1;
            } else if character == '%' {
                while self.next().is_some_and(|character| character != '\n') {}
            } else {
                break;
            }
        }
    }

    fn eat(&mut self, character: char) -> bool {
        let found = self.peek() == Some(character);
        self.position += usize::from(found);
        found
    }

    /// The control sequence at the cursor, without consuming it.
    fn peek_command(&self) -> Option<String> {
        if self.peek() != Some('\\') {
            return None;
        }
        let rest = &self.input[self.position + 1..];
        // Any letter goes on with a name in Pandoc, but not in LaTeX.
        let is_strict = self.is_strict;
        let letters: String = rest
            .iter()
            .take_while(|next| next.is_ascii_alphabetic() || is_strict && next.is_alphabetic())
            .collect();
        if letters.is_empty() {
            rest.first().map(char::to_string)
        } else {
            Some(letters)
        }
    }

    fn eat_command(&mut self, name: &str) -> bool {
        let found = self.peek_command().as_deref() == Some(name);
        if found {
            self.position += 1 + name.chars().count();
        }
        found
    }

    fn sequence(&mut self, end: End) -> Parsed<Vec<Expr>> {
        if self.depth >= MAX_DEPTH {
            return Err("TeX expression exceeds the nesting limit".into());
        }
        self.depth += 1;
        let start = self.position;
        let opening = std::mem::take(&mut self.opening);
        let in_later_cell = opening == Before::LaterCell;
        let mut sequence = Vec::new();
        let mut infix: Option<Infix> = None;
        loop {
            self.skip_space();
            let command = self.peek_command();
            let finished = match self.peek() {
                None => true,
                // `\substack` ends with the brace that closes its argument.
                // A `\left` group also ends at whatever ends the group around it.
                Some('}') => end.is_brace() || end.is_cell() || end == End::Right,
                Some('$') => matches!(end, End::Dollar | End::Right),
                Some('&') => end.is_cell() || end == End::Right,
                // The group around it tells what is wrong.
                Some('#' | '"') => end == End::Right,
                _ => match command.as_deref() {
                    Some("right") => end == End::Right,
                    Some("rVert") => end == End::Norm,
                    Some("\\" | "end" | "cr") => end.is_cell() || end == End::Right,
                    Some(")") if self.ends_with_command => {
                        matches!(end, End::Parenthesis | End::Right)
                    }
                    Some("]") if self.ends_with_command => {
                        matches!(end, End::SquareBracket | End::Right)
                    }
                    _ => false,
                },
            };
            if finished || self.peek().is_some_and(is_reserved) {
                let before = self.before(opening, start, !sequence.is_empty(), infix.as_ref());
                if !finished {
                    return Err(self.unexpected_in(end, before));
                }
                self.before_end = before;
                break;
            }
            if let Some(name @ ("over" | "choose" | "atop" | "brace" | "brack")) =
                command.as_deref()
            {
                let slash = self.position;
                self.position += 1 + name.len();
                if infix.is_some() {
                    self.command = (name.to_owned(), self.position);
                    let mistake = self.unknown_command();
                    return Err(if in_later_cell {
                        mistake.back_to(slash)
                    } else {
                        mistake
                    });
                }
                let numerator = std::mem::take(&mut sequence);
                infix = Some((name.to_owned(), numerator, self.position));
                continue;
            }
            if end == End::Unit && self.unit(&mut sequence)? {
                continue;
            }
            self.in_later_cell = in_later_cell;
            self.missing_end = end.command().filter(|_| {
                let (name, end) = &self.command;
                !is_style(name) || after_space(&self.input, *end) != self.position
            });
            if end == End::Operator && !matches!(self.peek(), Some('^' | '_' | '\'')) {
                // A script stands for itself in the name of an operator.
                sequence.extend(self.nucleus()?.map(|nucleus| nucleus.expression));
                continue;
            }
            let unit = command.filter(|_| end == End::Unit);
            self.item(&mut sequence).map_err(|mistake| match unit {
                Some(name) if mistake.is_command(&name) => mistake.in_unit(),
                _ => mistake,
            })?;
        }
        self.depth -= 1;
        settle_binary_operators(&mut sequence);
        let Some((name, mut numerator, _)) = infix else {
            return Ok(sequence);
        };
        settle_binary_operators(&mut numerator);
        let kind = if name == "over" {
            FractionKind::Normal
        } else {
            FractionKind::NoLine
        };
        let fraction = Expr::Fraction(
            kind,
            Box::new(Expr::from_sequence(numerator)),
            Box::new(Expr::from_sequence(sequence)),
        );
        let (open, close) = match name.as_str() {
            "choose" => ("(", ")"),
            "brace" => ("{", "}"),
            "brack" => ("[", "]"),
            _ => return Ok(vec![fraction]),
        };
        Ok(vec![Expr::Delimited(
            open.into(),
            vec![fraction],
            close.into(),
        )])
    }

    /// What stands between the start of a sequence and the cursor.
    fn before(
        &self,
        opening: Before,
        start: usize,
        has_items: bool,
        infix: Option<&Infix>,
    ) -> Before {
        let is_space = |character: &char| character.is_whitespace();
        let (name, end) = &self.command;
        let is_style = is_style(name);
        match (opening, infix) {
            (Before::LaterCell, _) => opening,
            // A command before the start was looked at by the sequence around
            // this one. To look again takes quadratic time.
            _ if is_style && *end >= start && after_space(&self.input, *end) == self.position => {
                Before::Style {
                    has_space: *end < self.position,
                }
            }
            (_, Some(_)) if has_items => Before::Denominator,
            (_, Some((_, _, end))) => Before::Infix {
                has_space: *end < self.position,
            },
            _ if has_items => Before::Items,
            _ if start == self.position => opening,
            (Before::Row | Before::RowCommand, _) => Before::RowStart,
            (Before::ArrayRow | Before::RowStart, _) => opening,
            _ if !self.input[start..self.position].iter().all(is_space) => Before::Ignored,
            _ => Before::Space,
        }
    }

    /// Read one nucleus with its scripts and append it.
    fn item(&mut self, sequence: &mut Vec<Expr>) -> Parsed<()> {
        let start = self.position;
        let in_later_cell = std::mem::take(&mut self.in_later_cell);
        let missing_end = self.missing_end.take();
        let is_command = self.peek() == Some('\\');
        // A `\left` group needs no end, so that its items are those of the cell.
        let is_left = in_later_cell && self.peek_command().as_deref() == Some("left");
        self.in_later_cell = is_left;
        let is_bare = matches!(self.peek(), Some('^' | '_'));
        let base = if self.peek() == Some('\'') {
            // Primes after nothing stand for themselves.
            let mark = self.primes();
            Some(Nucleus::plain(Expr::Identifier(mark.into())))
        } else if is_bare {
            Some(Nucleus::plain(Expr::Identifier(String::new())))
        } else {
            self.nucleus().map_err(|mistake| {
                if in_later_cell && is_command && !(is_left && mistake.is_settled()) {
                    mistake.back_to(start)
                } else if let Some(missing_end) = missing_end.filter(|_| is_command) {
                    self.instead_of_end(start, missing_end, mistake)
                } else {
                    mistake
                }
            })?
        };
        self.in_later_cell = false;
        if let Some(base) = base {
            let mut expression = self.scripts(base, in_later_cell)?;
            // Scripts on nothing are the base of those after them, once.
            if is_bare {
                expression = self.scripts(Nucleus::plain(expression), in_later_cell)?;
            }
            sequence.push(expression);
        }
        Ok(())
    }

    /// Read one to four primes as one mark.
    fn primes(&mut self) -> &'static str {
        let mut primes = 0;
        while primes < 4 && self.eat('\'') {
            primes += 1;
        }
        ["′", "″", "‴", "⁗"][primes.max(1) - 1]
    }

    /// The script after the `^` or `_` at the cursor.
    fn script(&mut self, in_later_cell: bool) -> Parsed<Box<Expr>> {
        let start = self.position;
        self.position += 1;
        match self.argument_of(Argument::Script) {
            Ok(script) => Ok(Box::new(script)),
            Err(mistake) if in_later_cell => Err(mistake.back_to(start)),
            Err(mistake) => Err(mistake),
        }
    }

    fn scripts(&mut self, nucleus: Nucleus, in_later_cell: bool) -> Parsed<Expr> {
        let mut limits = nucleus.limits.or_else(|| usual_limits(&nucleus.expression));
        loop {
            self.skip_space();
            if self.eat_command("limits") {
                limits = Some(Limits::Fixed);
            } else if self.eat_command("nolimits") {
                limits = None;
            } else {
                break;
            }
        }
        let mut sub = None;
        let mut sup = None;
        loop {
            self.skip_space();
            match self.peek() {
                Some('^') if sup.is_none() => {
                    sup = Some(self.script(in_later_cell)?);
                }
                Some('_') if sub.is_none() => {
                    sub = Some(self.script(in_later_cell)?);
                }
                Some('\'') if sup.is_none() => {
                    let mark = self.primes();
                    sup = Some(Box::new(Expr::Symbol(Class::Operator, mark.into())));
                }
                _ => break,
            }
        }
        if sub.is_none() && sup.is_none() {
            return Ok(nucleus.expression);
        }
        let base = Box::new(nucleus.expression);
        // Scripts stand over and under a brace or bracket.
        if let Expr::Accent { mark, .. } = base.as_ref()
            && matches!(mark.as_str(), "⏞" | "⏟" | "⎴" | "⎵")
        {
            return Ok(Expr::Stacked {
                limits: Limits::Fixed,
                base,
                under: sub,
                over: sup,
            });
        }
        Ok(match limits {
            Some(limits) => Expr::Stacked {
                limits,
                base,
                under: sub,
                over: sup,
            },
            None => Expr::Script { base, sub, sup },
        })
    }

    /// A braced group, or the single token TeX would take as an argument.
    fn argument(&mut self) -> Parsed<Expr> {
        self.argument_of(Argument::Token)
    }

    fn argument_of(&mut self, kind: Argument) -> Parsed<Expr> {
        if self.depth >= MAX_DEPTH {
            return Err("TeX expression exceeds the nesting limit".into());
        }
        self.depth += 1;
        let argument = self.argument_token(kind);
        self.depth -= 1;
        argument
    }

    /// What comes after `\bmod` and its kind: a whole number or another item, with
    /// its scripts.
    fn modulus(&mut self) -> Parsed<Expr> {
        let mut items = Vec::new();
        loop {
            self.skip_space();
            let is_missing = self
                .peek()
                .is_none_or(|next| next != '{' && is_reserved(next));
            if is_missing || self.depth >= MAX_DEPTH {
                return self.argument_of(Argument::Item);
            }
            self.depth += 1;
            let item = self.item(&mut items);
            self.depth -= 1;
            item?;
            // A label is no item.
            if let Some(modulus) = items.pop() {
                return Ok(modulus);
            }
        }
    }

    fn argument_token(&mut self, kind: Argument) -> Parsed<Expr> {
        self.skip_space();
        let is_token = kind == Argument::Token;
        let next = self.peek();
        if self.is_strict
            && let Some(name) = self.peek_command()
        {
            let end = self.position + 1 + name.chars().count();
            let is_name = kind == Argument::Classed && name == "operatorname";
            if is_name || is_token && is_refused_argument(&name) {
                return Err(self.after_command(end));
            }
            if is_token && name == "not" {
                self.position = end;
                self.command = (name, end);
                self.skip_space();
                if matches!(self.peek(), None | Some('}')) {
                    return Err(self.missing_argument(kind).without_command());
                }
                return self.boxed_argument().map(struck);
            }
            if !is_token && is_style(&name) {
                self.command = (name, end);
                return Err(self.unknown_command());
            }
        }
        let is_plain = next.is_some_and(|next| !is_reserved(next) && !matches!(next, '^' | '_'));
        if let Some(end) = self.compound_end.take()
            && is_token
            && !is_plain
        {
            return Err(self.after_command(end));
        }
        let Some(next) = next.filter(|next| is_token && *next != '}' || !is_reserved(*next)) else {
            return Err(self.missing_argument(kind));
        };
        let compound_end = self
            .peek_command()
            .filter(|name| is_token && is_compound(name))
            .map(|name| self.position + 1 + name.chars().count());
        let command = std::mem::take(&mut self.command);
        let argument = match next {
            '{' => {
                self.position += 1;
                Expr::from_sequence(self.braced()?)
            }
            _ if next.is_ascii_digit() && kind == Argument::Classed => Expr::Number(self.number()),
            _ if next.is_ascii_digit() => {
                self.position += 1;
                Expr::Number(next.to_string())
            }
            '\'' => Expr::Identifier(self.primes().into()),
            // A command takes any character.
            _ if is_reserved(next)
                || is_token && matches!(next, '^' | '_')
                || is_token && self.is_strict && next != '\\' && Self::is_plain_argument(next) =>
            {
                self.position += 1;
                Expr::Identifier(next.to_string())
            }
            // Scripts on nothing are the script of what stands before.
            '^' | '_' => {
                let script = Some(self.script(false)?);
                let base = Box::new(Expr::Identifier(String::new()));
                let (sub, sup) = if next == '^' {
                    (None, script)
                } else {
                    (script, None)
                };
                Expr::Script { base, sub, sup }
            }
            '\\' if is_token => self.command_argument()?,
            _ => match self.nucleus()? {
                Some(nucleus) => nucleus.expression,
                None => self.argument_of(kind)?,
            },
        };
        self.command = command;
        self.compound_end = compound_end;
        self.after_reserved = is_token && is_reserved(next);
        self.after_character =
            is_token && !matches!(next, '{' | '\\') && Self::is_plain_argument(next);
        Ok(argument)
    }

    /// A command as the argument of another. If it cannot be read, Pandoc finds
    /// the mistake after its name, except in an accent or a root.
    fn command_argument(&mut self) -> Parsed<Expr> {
        let name = self.peek_command().unwrap_or_default();
        let end = self.position + 1 + name.chars().count();
        // `\frac & \text{a}` in a table lacks its arguments.
        if self.after_reserved && is_compound(&name) {
            return Err(self.after_command(end));
        }
        match self.nucleus() {
            Ok(Some(nucleus)) => Ok(nucleus.expression),
            Ok(None) => self.argument(),
            Err(mistake @ Mistake::Other(_)) => Err(mistake),
            Err(_) if name.is_empty() => Err(Mistake::next(self.input.len(), None)),
            Err(mistake) if accent(&name).is_some() || matches!(name.as_str(), "sqrt" | "surd") => {
                Err(mistake.without_command())
            }
            Err(_) => Err(self.after_command(end)),
        }
    }

    /// The rest of a group whose opening brace has been read.
    fn braced(&mut self) -> Parsed<Vec<Expr>> {
        self.braced_until(End::Brace)
    }

    fn braced_until(&mut self, end: End) -> Parsed<Vec<Expr>> {
        let mut sequence = self.sequence(end)?;
        if self.eat('}') {
            keep_lone_operator(&mut sequence);
            Ok(sequence)
        } else {
            Err(self.unexpected_in(end, self.before_end))
        }
    }

    fn boxed_argument(&mut self) -> Parsed<Box<Expr>> {
        self.argument().map(Box::new)
    }

    /// The raw source of a braced argument.
    fn raw_argument(&mut self) -> Parsed<Vec<char>> {
        self.skip_space();
        if !self.eat('{') {
            return Err(self.missing_brace());
        }
        let start = self.position;
        let mut depth = 1usize;
        while let Some(character) = self.next() {
            match character {
                '\\' => {
                    self.next();
                }
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(self.input[start..self.position - 1].to_vec());
                    }
                }
                _ => {}
            }
        }
        Err(self.unclosed_argument(start))
    }

    fn raw_text(&mut self) -> Parsed<String> {
        self.raw_argument()
            .map(|characters| characters.into_iter().collect())
    }

    fn optional_argument(&mut self) -> Parsed<Option<Vec<Expr>>> {
        self.skip_space();
        if !self.eat('[') {
            return Ok(None);
        }
        if self.depth >= MAX_DEPTH {
            return Err("TeX expression exceeds the nesting limit".into());
        }
        self.depth += 1;
        let command = std::mem::take(&mut self.command);
        let start = self.position;
        let mut sequence = Vec::new();
        loop {
            self.skip_space();
            if self.eat(']') {
                self.depth -= 1;
                self.command = command;
                settle_binary_operators(&mut sequence);
                return Ok(Some(sequence));
            }
            if self.peek().is_none_or(is_reserved) {
                let before = self.before(Before::Start, start, !sequence.is_empty(), None);
                return Err(self.unexpected_in(End::Bracket, before));
            }
            self.item(&mut sequence)?;
        }
    }

    /// Read one nucleus; `None` for commands that leave nothing behind.
    fn nucleus(&mut self) -> Parsed<Option<Nucleus>> {
        let Some(character) = self.peek() else {
            return Err("missing TeX expression".into());
        };
        if character == '\\' {
            return self.command();
        }
        if character.is_ascii_digit()
            || character == '.'
                && self
                    .input
                    .get(self.position + 1)
                    .is_some_and(char::is_ascii_digit)
        {
            return Ok(Some(Nucleus::plain(Expr::Number(self.number()))));
        }
        self.position += 1;
        let expression = match character {
            '{' => {
                let sequence = self.braced()?;
                Expr::from_sequence(sequence)
            }
            '~' => Expr::Space(222),
            '`' if self.eat('`') => Expr::Text(Style::Normal, "“".into()),
            ':' if self.eat('=') => Expr::Symbol(Class::Relation, ":=".into()),
            _ => {
                if let Ok(index) =
                    CHARACTERS.binary_search_by(|(symbol, _, _)| symbol.cmp(&character))
                {
                    let (_, text, meaning) = CHARACTERS[index];
                    return Ok(Some(nucleus(text, meaning)));
                }
                if let Some(class) = classes::class(character) {
                    Expr::Symbol(class, character.to_string())
                } else if is_letter(character) {
                    Expr::Identifier(character.to_string())
                } else {
                    let text = character.to_string();
                    let command = COMMANDS.iter().find(|(_, symbol, _)| *symbol == text);
                    if let Some((_, text, meaning)) = command {
                        return Ok(Some(nucleus(text, *meaning)));
                    }
                    Expr::Symbol(Class::Ordinary, text)
                }
            }
        };
        Ok(Some(Nucleus::plain(expression)))
    }

    fn number(&mut self) -> String {
        let mut number = String::new();
        let mut has_point = false;
        while let Some(character) = self.peek() {
            let is_point = character == '.'
                && !has_point
                && self
                    .input
                    .get(self.position + 1)
                    .is_some_and(char::is_ascii_digit);
            if !character.is_ascii_digit() && !is_point {
                break;
            }
            has_point |= is_point;
            number.push(character);
            self.position += 1;
        }
        number
    }

    fn command(&mut self) -> Parsed<Option<Nucleus>> {
        let Some(name) = self.peek_command() else {
            return Err(Mistake::next(self.input.len(), None));
        };
        self.position += 1 + name.chars().count();
        self.command = (name.clone(), self.position);
        self.after_character = false;
        self.after_reserved = false;
        self.compound_end = None;
        if let Some(index) = self.macro_place(&name) {
            self.expand(index)?;
            return Ok(None);
        }
        if let Some(width) = space(&name) {
            return Ok(Some(Nucleus::plain(Expr::Space(width))));
        }
        if let Some((above, mark)) = accent(&name) {
            let base = self.boxed_argument()?;
            return Ok(Some(Nucleus::plain(Expr::Accent {
                above,
                mark: mark.into(),
                base,
            })));
        }
        if let Some(style) = math_style(&name) {
            let content = match self.argument()? {
                Expr::Group(children) => children,
                Expr::Symbol(Class::Binary, text) => vec![Expr::Symbol(Class::Ordinary, text)],
                single => vec![single],
            };
            // `\mathbf` is upright, the other bold commands keep the slant.
            let styled = Expr::Styled(style, content);
            return Ok(Some(Nucleus::plain(if name == "mathbf" {
                Expr::Styled(Style::Normal, vec![styled])
            } else {
                styled
            })));
        }
        if let Some(style) = text_style(&name) {
            return self.text(style).map(Nucleus::plain).map(Some);
        }
        if let Some(percent) = scale(&name) {
            let delimiter = self.delimiter()?;
            return Ok(Some(Nucleus::plain(Expr::Scaled(
                percent,
                Box::new(delimiter),
            ))));
        }
        if name == "lVert"
            && let Some(norm) = self.norm()
        {
            return Ok(Some(Nucleus::plain(norm)));
        }
        if let Some((text, meaning)) = meaning(&name) {
            return Ok(Some(nucleus(text, meaning)));
        }
        if let Some(quantity) = self.quantity(&name)? {
            return Ok(Some(Nucleus::plain(quantity)));
        }
        let expression = match name.as_str() {
            // Not an accent here: what follows is an expression of its own.
            "^" => Expr::Symbol(Class::Ordinary, "^".into()),
            _ if text_commands::is_accent(&name) => self.accented_letter(&name)?,
            "char" => {
                self.only_strict()?;
                let character = self.named_character(self.position)?;
                Expr::Text(Style::Normal, character.into())
            }
            "textasciicircum" | "textasciitilde" | "textbackslash" => {
                let letter = text_commands::letter(&name).unwrap_or_default();
                Expr::Text(Style::Normal, letter.into())
            }
            "frac" => self.fraction(FractionKind::Normal)?,
            "dfrac" => self.fraction(FractionKind::Display)?,
            "tfrac" => self.fraction(FractionKind::Text)?,
            "binom" => Expr::Delimited(
                "(".into(),
                vec![self.fraction(FractionKind::NoLine)?],
                ")".into(),
            ),
            "genfrac" => self.general_fraction()?,
            "sqrt" | "surd" => {
                let index = self.optional_argument()?.map(Expr::from_sequence);
                self.skip_space();
                let is_last = match self.peek() {
                    None | Some('}') => true,
                    Some('\\') if self.ends_with_command => {
                        matches!(self.peek_command().as_deref(), Some(")" | "]"))
                    }
                    _ => false,
                };
                if name == "sqrt" && index.is_none() && is_last {
                    let root = Expr::Symbol(Class::Operator, "√".into());
                    return Ok(Some(Nucleus::plain(root)));
                }
                // Pandoc takes a root without an argument for a symbol, so that
                // a mistake in the command after it is that of the command.
                let is_symbol = name == "sqrt" && index.is_none() && self.peek() == Some('\\');
                let content = self.argument_of(if is_symbol {
                    Argument::Item
                } else {
                    Argument::Token
                })?;
                Expr::Root(index.map(Box::new), Box::new(content))
            }
            "left" => self.delimited()?,
            "middle" => match self.delimiter() {
                Ok(Expr::Symbol(_, text)) => Expr::Middle(text),
                _ => return Err(self.unknown_command()),
            },
            "begin" => self.environment()?,
            "substack" => {
                self.skip_space();
                if !self.eat('{') {
                    return Err(self.missing_brace());
                }
                let rows = self.rows(End::Substack, Before::Start)?;
                if !self.eat('}') {
                    return Err(self.unexpected_in(End::Substack, self.before_end));
                }
                let rows = rows
                    .into_iter()
                    .map(|row| {
                        row.into_iter()
                            .map(|cell| vec![Expr::from_sequence(cell)])
                            .collect()
                    })
                    .collect();
                array(rows, Vec::new())
            }
            "overset" | "stackrel" => {
                let over = Some(self.boxed_argument()?);
                Expr::Stacked {
                    limits: Limits::Fixed,
                    base: self.boxed_argument()?,
                    under: None,
                    over,
                }
            }
            "underset" => {
                let under = Some(self.boxed_argument()?);
                Expr::Stacked {
                    limits: Limits::Fixed,
                    base: self.boxed_argument()?,
                    under,
                    over: None,
                }
            }
            "xrightarrow" | "xleftarrow" => {
                let under = self.optional_argument()?.map(Expr::from_sequence);
                let arrow = if name == "xrightarrow" { "→" } else { "←" };
                Expr::Stacked {
                    limits: Limits::Fixed,
                    base: Box::new(Expr::Symbol(Class::Relation, arrow.into())),
                    under: under.map(Box::new),
                    over: Some(self.boxed_argument()?),
                }
            }
            "operatorname" => {
                let limits = self.eat('*').then_some(Limits::Movable);
                let expression = self.operator()?;
                return Ok(Some(Nucleus { expression, limits }));
            }
            "mathop" => {
                self.skip_space();
                if self.peek() != Some('{') {
                    self.only_strict()?;
                }
                match self.peek() {
                    None | Some('}') => return Err(self.missing_operator_name()),
                    Some('\'') => Expr::Symbol(Class::Operator, self.primes().into()),
                    Some('0'..='9') => Expr::Function(self.number()),
                    _ => match self.argument_of(Argument::Classed)? {
                        Expr::Symbol(_, text) | Expr::Identifier(text) if !text.is_empty() => {
                            Expr::Symbol(Class::Operator, text)
                        }
                        Expr::Text(style, text) => {
                            Expr::Symbol(Class::Operator, mathml::restyle(style, &text))
                        }
                        // Pandoc loses what is no text.
                        other => match operator_name(&other) {
                            Some(name) => Expr::Function(name),
                            None => {
                                self.only_strict()?;
                                other
                            }
                        },
                    },
                }
            }
            "mathbin" | "mathrel" | "mathord" | "mathopen" | "mathclose" | "mathpunct" => {
                let class = match name.as_str() {
                    "mathbin" => Class::Binary,
                    "mathrel" => Class::Relation,
                    "mathopen" => Class::Open,
                    "mathclose" => Class::Close,
                    "mathpunct" => Class::Punctuation,
                    _ => Class::Ordinary,
                };
                match self.argument_of(Argument::Classed)? {
                    Expr::Symbol(_, text)
                    | Expr::Identifier(text)
                    | Expr::Text(Style::Normal, text) => Expr::Symbol(class, text),
                    Expr::Text(style, text) => Expr::Styled(style, vec![Expr::Symbol(class, text)]),
                    group @ Expr::Group(_) => group,
                    // What is no symbol stays a group of its own.
                    other => Expr::Group(vec![other]),
                }
            }
            "bmod" | "mod" => {
                let modulus = self.modulus()?;
                Expr::Group(vec![
                    Expr::Space(if name == "mod" { 444 } else { 222 }),
                    Expr::Function("mod".into()),
                    Expr::Space(222),
                    modulus,
                ])
            }
            "pmod" => {
                let modulus = self.modulus()?;
                Expr::Group(vec![
                    Expr::Space(222),
                    Expr::Symbol(Class::Open, "(".into()),
                    Expr::Function("mod".into()),
                    Expr::Space(222),
                    modulus,
                    Expr::Symbol(Class::Close, ")".into()),
                ])
            }
            "pod" => Expr::Group(vec![
                Expr::Space(222),
                Expr::Symbol(Class::Open, "(".into()),
                self.modulus()?,
                Expr::Symbol(Class::Close, ")".into()),
            ]),
            "boxed" => Expr::Boxed(self.boxed_argument()?),
            "phantom" => Expr::Phantom(self.boxed_argument()?),
            "cancel" => Expr::Struck(Strike::Up, self.boxed_argument()?),
            "bcancel" => Expr::Struck(Strike::Down, self.boxed_argument()?),
            "xcancel" => Expr::Struck(Strike::Cross, self.boxed_argument()?),
            "ensuremath" => {
                self.skip_space();
                if self.peek() != Some('{') {
                    return Err(self.missing_brace());
                }
                self.argument()?
            }
            // A link in a formula is its text.
            "hyperref" => {
                self.skip_space();
                if self.eat('[') {
                    let start = self.position;
                    while let Some(character) = self.next()
                        && character != ']'
                    {}
                    if self.input[self.position - 1] != ']' {
                        let before = if start == self.position {
                            Before::Start
                        } else {
                            Before::Items
                        };
                        return Err(self.unexpected_in(End::Bracket, before));
                    }
                    self.skip_space();
                }
                if self.peek() != Some('{') {
                    return Err(self.missing_brace());
                }
                self.argument()?
            }
            "medspace" => Expr::Symbol(Class::Ordinary, "\u{205f}".into()),
            "hspace" => Expr::Space(self.length()?),
            "mspace" => Expr::Space(self.math_units()?),
            "not" => self.negation()?,
            _ if is_style(&name) => {
                if self.is_strict
                    && let Some(mistake) = self.nothing_to_style()
                {
                    return Err(mistake);
                }
                return Ok(None);
            }
            "nonumber" | "allowbreak" => return Ok(None),
            "color" if self.is_strict => return self.colored(),
            "color" | "label" | "tag" => {
                if name == "tag" {
                    self.eat('*');
                }
                self.raw_argument()?;
                return Ok(None);
            }
            "newcommand" | "renewcommand" | "providecommand" => {
                let command = self.command.clone();
                // Pandoc takes no definition in the formulas of a text.
                if self.is_strict || self.in_text || self.define().is_err() {
                    self.command = command;
                    return Err(self.unknown_command());
                }
                return Ok(None);
            }
            "end" => return Err(self.after_command(self.position)),
            _ => return Err(self.unknown_command()),
        };
        Ok(Some(Nucleus::plain(expression)))
    }

    /// The character after a text accent, alone or in braces. Without one the
    /// name of the accent stands for itself.
    fn accented_letter(&mut self, name: &str) -> Parsed<Expr> {
        self.position = after_space(&self.input, self.position);
        while let Some(command) = self.peek_command()
            && let Some(index) = self.macro_place(&command)
        {
            self.eat_command(&command);
            self.expand(index)?;
            self.position = after_space(&self.input, self.position);
        }
        let braced = (self.peek() == Some('{')).then(|| {
            let start = after_space(&self.input, self.position + 1);
            let base = self.input.get(start).filter(|base| **base != '}');
            let end = base.map_or(start, |_| after_space(&self.input, start + 1));
            (base.copied(), end)
        });
        let base = match braced {
            Some((base, end)) if self.input.get(end) == Some(&'}') => {
                self.position = end + 1;
                base
            }
            _ => self.next(),
        };
        let text = base.map_or_else(
            || name.to_owned(),
            |base| text_commands::accented(name, base),
        );
        Ok(Expr::Text(Style::Normal, text))
    }

    /// Refuse a form unless this is the strict reading. What Pandoc refuses is
    /// converted only if it consists of the older forms, such as `\frac`.
    fn only_strict(&self) -> Parsed<()> {
        if self.is_strict {
            Ok(())
        } else {
            Err("a form that is read only as Pandoc reads it".into())
        }
    }

    /// What `\operatorname` stands for.
    fn operator(&mut self) -> Parsed<Expr> {
        self.skip_space();
        let start = self.position;
        let argument = match self.peek() {
            None | Some('}') => return Err(self.missing_operator_name()),
            Some('{') => {
                let text: String = self
                    .raw_argument()
                    // What is missing at the end is told by what stands before.
                    .unwrap_or_else(|_| vec!['{'])
                    .into_iter()
                    .filter(|character| !character.is_whitespace())
                    .collect();
                if !text.contains(['\\', '{', '}', '$', '^', '_', '~', '%'])
                    && !(self.is_strict && text.contains(is_reserved))
                {
                    return Ok(Expr::Function(text));
                }
                self.position = start + 1;
                Expr::from_sequence(self.braced_until(End::Operator)?)
            }
            Some('\\') => {
                self.only_strict()?;
                // The sign of a root is a name, and what follows it is not.
                if self.eat_command("sqrt") {
                    return Ok(Expr::Function("√".into()));
                }
                let argument = self.argument()?;
                if self.after_character
                    && let Some(mistake) = self.ignored_after_name()
                {
                    return Err(mistake);
                }
                argument
            }
            Some(next) => {
                self.only_strict()?;
                self.position += 1;
                let mut text = String::from(if next == '~' { '\u{a0}' } else { next });
                while next == '\'' && text.len() < 4 && self.eat('\'') {
                    text.push('\'');
                }
                if next == ':' && self.eat('=') {
                    text.push('=');
                }
                if Self::is_plain_argument(next)
                    && let Some(mistake) = self.ignored_after_name()
                {
                    return Err(mistake);
                }
                return Ok(Expr::Function(text));
            }
        };
        Ok(match operator_name(&argument) {
            Some(text) => Expr::Function(text),
            None => {
                self.only_strict()?;
                Expr::Styled(Style::Normal, vec![argument])
            }
        })
    }

    /// An argument in braces that is a formula and leaves nothing behind.
    fn ignored_formula(&mut self) -> Parsed<()> {
        self.skip_space();
        if self.is_strict && self.eat('{') {
            self.braced().map(|_| ())
        } else {
            self.raw_argument().map(|_| ())
        }
    }

    /// The argument after `\color`, without its color.
    fn colored(&mut self) -> Parsed<Option<Nucleus>> {
        self.ignored_formula()?;
        self.command.1 = self.position;
        self.skip_space();
        match self.peek() {
            None | Some('}') => Err(self.missing_argument(Argument::Token).without_command()),
            Some('\\') => Ok(Some(Nucleus::plain(self.argument()?))),
            _ => Ok(None),
        }
    }

    fn define(&mut self) -> Parsed<()> {
        self.skip_space();
        let braced = self.eat('{');
        let name = self
            .peek_command()
            .ok_or_else(|| "missing name in TeX macro definition".to_owned())?;
        self.position += 1 + name.chars().count();
        if braced && !self.eat('}') {
            return Err("malformed TeX macro definition".into());
        }
        let parameters = match self.optional_argument()?.as_deref() {
            None => 0,
            Some([Expr::Number(count)]) => count
                .parse()
                .ok()
                .filter(|count| *count <= 9)
                .ok_or_else(|| "invalid TeX macro parameter count".to_owned())?,
            Some(_) => return Err("invalid TeX macro parameter count".into()),
        };
        let body = self.raw_argument()?;
        let places = self.macro_places.entry(name.clone()).or_default();
        places.push(self.macros.len());
        self.macros.push(Macro {
            name,
            parameters,
            body,
        });
        Ok(())
    }

    fn macro_place(&self, name: &str) -> Option<usize> {
        self.macro_places.get(name)?.last().copied()
    }

    /// Replace a macro call with its body, in place.
    fn expand(&mut self, index: usize) -> Parsed<()> {
        self.expansions += 1;
        if self.expansions > MAX_MACRO_EXPANSIONS {
            return Err("too many TeX macro expansions".into());
        }
        let mut arguments = Vec::new();
        for _ in 0..self.macros[index].parameters {
            self.skip_space();
            if self.peek() == Some('{') {
                arguments.push(self.raw_argument()?);
            } else if let Some(command) = self.peek_command() {
                self.position += 1 + command.chars().count();
                arguments.push(format!("\\{command}").chars().collect());
            } else {
                let token = self
                    .next()
                    .ok_or_else(|| "missing TeX macro argument".to_owned())?;
                arguments.push(vec![token]);
            }
        }
        let mut expansion = Vec::new();
        let room = MAX_SOURCE_BYTES.saturating_sub(self.input.len());
        fill(&self.macros[index].body, &arguments, room, &mut expansion)?;
        if expansion.last().is_some_and(char::is_ascii_alphabetic) {
            expansion.push(' ');
        }
        self.insertions.push((self.position, expansion.len()));
        self.input.splice(self.position..self.position, expansion);
        Ok(())
    }

    fn length(&mut self) -> Parsed<i32> {
        let start = after_space(&self.input, self.position) + 1;
        let text = match self.raw_text() {
            Err(_) if self.input.get(start - 1) == Some(&'{') => {
                return Err(self.wrong_length(start));
            }
            text => text?,
        };
        let text = text.trim();
        let split = text
            .find(|character: char| character.is_ascii_alphabetic())
            .unwrap_or(text.len());
        let (number, unit) = text.split_at(split);
        let number: f64 = number
            .trim()
            .parse()
            .map_err(|_| self.wrong_length(start))?;
        // Pandoc knows these units only.
        let per_unit = match unit {
            "em" => 1000.0,
            "pt" => 1000.0 / 12.0,
            "in" => 6000.0,
            "cm" => 50_000.0 / 21.0,
            _ => return Err(self.wrong_length(start)),
        };
        Ok((number * per_unit).round().clamp(-1e6, 1e6) as i32)
    }

    /// The argument of `\\mspace`: a whole number of math units.
    fn math_units(&mut self) -> Parsed<i32> {
        let start = after_space(&self.input, self.position) + 1;
        let text = match self.raw_text() {
            Err(_) if self.input.get(start - 1) == Some(&'{') => {
                return Err(self.wrong_length(start));
            }
            text => text?,
        };
        text.strip_suffix("mu")
            .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|digits| digits.parse::<f64>().ok())
            .map(|units| (units * 1000.0 / 18.0).round().min(1e6) as i32)
            .ok_or_else(|| self.wrong_length(start))
    }

    fn negation(&mut self) -> Parsed<Expr> {
        self.skip_space();
        let command = self.peek_command().filter(|_| self.is_strict);
        // Pandoc takes a root for a symbol.
        if command.as_deref() == Some("sqrt") {
            return Err(self.after_command(self.position + r"\sqrt".len()));
        }
        match self.peek() {
            Some('{') => {
                self.only_strict()?;
                return self.boxed_argument().map(struck);
            }
            Some(next)
                if self.is_strict
                    && !next.is_ascii_digit()
                    && !matches!(next, '\\' | '}')
                    && Self::is_plain_argument(next) =>
            {
                self.position += 1;
                return Ok(Expr::Identifier(negated(&next.to_string())));
            }
            _ => {}
        }
        let is_prime = self.peek() == Some('\'');
        match self.argument()? {
            _ if command.as_deref() == Some("not") || is_prime => {
                Err(self.after_command(self.position))
            }
            Expr::Symbol(Class::Relation, text) => {
                Ok(Expr::Symbol(Class::Relation, negated(&text)))
            }
            Expr::Identifier(text) => Ok(Expr::Identifier(text + "\u{338}")),
            Expr::Number(text) => Ok(Expr::Number(text + "\u{338}")),
            _ if self.after_character => Err(self.after_character()),
            _ => Err(self.after_command(self.position)),
        }
    }

    fn fraction(&mut self, kind: FractionKind) -> Parsed<Expr> {
        let numerator = self.boxed_argument()?;
        Ok(Expr::Fraction(kind, numerator, self.boxed_argument()?))
    }

    fn general_fraction(&mut self) -> Parsed<Expr> {
        let side = |parser: &mut Self| -> Parsed<String> {
            parser.skip_space();
            let sequence = if parser.eat('{') {
                parser.braced()?
            } else {
                vec![parser.delimiter()?]
            };
            match sequence.as_slice() {
                [] => Ok(String::new()),
                [Expr::Symbol(_, text)] => Ok(text.clone()),
                _ => Err("invalid TeX delimiter".into()),
            }
        };
        let open = side(self)?;
        let close = side(self)?;
        let thickness = self.raw_text()?;
        let style = self.raw_text()?;
        let kind = if thickness.trim().starts_with('0') {
            FractionKind::NoLine
        } else if style.trim() == "0" {
            FractionKind::Display
        } else {
            FractionKind::Normal
        };
        let fraction = self.fraction(kind)?;
        // Without delimiters it still is a fence, with nothing at its sides.
        Ok(Expr::Delimited(open, vec![fraction], close))
    }

    /// A single delimiter symbol; `.` is not one.
    fn delimiter(&mut self) -> Parsed<Expr> {
        self.skip_space();
        let start = self.position;
        let expression = if let Some(name) = self.peek_command() {
            self.position += 1 + name.chars().count();
            match meaning(&name) {
                // Pandoc takes none of the arrows here, nor these brackets, nor
                // those of `unicode-math`.
                Some((text, Meaning::Symbol(class @ (Class::Open | Class::Close))))
                    if !matches!(text, "⟮" | "⟯" | "⌞" | "⌟") && !is_of_unicode_math(&name) =>
                {
                    Expr::Symbol(class, text.into())
                }
                _ => return Err(self.after_command(self.position)),
            }
        } else {
            match self.next() {
                Some('<') => Expr::Symbol(Class::Open, "⟨".into()),
                Some('>') => Expr::Symbol(Class::Close, "⟩".into()),
                Some(character) => CHARACTERS
                    .binary_search_by(|(symbol, _, _)| symbol.cmp(&character))
                    .ok()
                    .and_then(|index| match CHARACTERS[index] {
                        (_, text, Meaning::Symbol(class)) => Some(Expr::Symbol(class, text.into())),
                        _ => None,
                    })
                    .ok_or_else(|| {
                        self.position = start;
                        self.missing_delimiter()
                    })?,
                None => return Err(self.missing_delimiter()),
            }
        };
        Ok(expression)
    }

    fn fence(&mut self) -> Parsed<String> {
        self.skip_space();
        if self.eat('.') {
            return Ok(String::new());
        }
        let start = self.position;
        match self.delimiter()? {
            Expr::Symbol(Class::Open | Class::Close, text) => Ok(text),
            _ => {
                self.position = start;
                Err(self.missing_delimiter())
            }
        }
    }

    fn delimited(&mut self) -> Parsed<Expr> {
        let in_later_cell = std::mem::take(&mut self.in_later_cell);
        let open = self.fence()?;
        if in_later_cell {
            self.opening = Before::LaterCell;
        }
        let mut content = self.sequence(End::Right).map_err(Mistake::settled)?;
        ungroup(&mut content);
        // Without `\right` the group is closed by nothing.
        let close = if self.eat_command("right") {
            self.command = ("right".to_owned(), self.position);
            self.fence()?
        } else {
            String::new()
        };
        Ok(Expr::Delimited(open, content, close))
    }

    /// What follows `\lVert` up to its `\rVert`. Without one, the bar is a
    /// symbol of its own and nothing is consumed.
    fn norm(&mut self) -> Option<Expr> {
        let (start, depth) = (self.position, self.depth);
        let (macros, insertions) = (self.macros.len(), self.insertions.len());
        // The place alone is not enough: the body of a macro that is taken out
        // again can have had a bar at the same distance from the end.
        let place = (insertions, self.input.len() - start);
        if self.open_norms.contains(&place) {
            return None;
        }
        let command = self.command.clone();
        if let Ok(mut content) = self.sequence(End::Norm)
            && self.eat_command("rVert")
        {
            ungroup(&mut content);
            return Some(Expr::Delimited("‖".into(), content, "‖".into()));
        }
        // The macros after the bar are read again, so take their bodies out.
        for (position, length) in self.insertions.drain(insertions..).rev() {
            self.input.drain(position..position + length);
        }
        for entry in self.macros.drain(macros..) {
            if let Some(places) = self.macro_places.get_mut(&entry.name) {
                places.pop();
            }
        }
        self.position = start;
        self.depth = depth;
        // It can have ended in a body that is gone.
        self.command = command;
        self.open_norms.insert(place);
        None
    }

    /// The rows after `opening`, which tells an `array` from other tables.
    fn rows(&mut self, end: End, mut opening: Before) -> Parsed<Vec<Vec<Vec<Expr>>>> {
        let mut rows = vec![Vec::new()];
        let after_row = if end == End::Substack || opening == Before::RowStart {
            Before::ArrayRow
        } else {
            Before::Row
        };
        loop {
            let mut start = self.position;
            self.skip_space();
            while self.eat_command("hline") {
                opening = Before::RowCommand;
                start = self.position;
                self.skip_space();
            }
            self.opening = self.before(opening, start, false, None);
            let mut cell = self.sequence(end)?;
            // Braces around all of a cell group nothing.
            while let [Expr::Group(inner)] = cell.as_mut_slice() {
                cell = std::mem::take(inner);
            }
            if let Some(row) = rows.last_mut() {
                row.push(cell);
            }
            if self.eat('&') {
                opening = Before::LaterCell;
                continue;
            }
            let is_word = self.eat_command("cr");
            if is_word || self.eat_command("\\") {
                opening = if is_word {
                    Before::RowCommand
                } else {
                    after_row
                };
                let start = self.position;
                self.skip_space();
                if self.peek() != Some('[') {
                    self.position = start;
                } else if !self.input[self.position..].contains(&']') {
                    // Read it as a formula, for the mistake in it.
                    self.optional_argument()?;
                } else {
                    opening = Before::RowStart;
                    while self.next().is_some_and(|character| character != ']') {}
                }
                rows.push(Vec::new());
                continue;
            }
            return Ok(rows);
        }
    }

    fn environment(&mut self) -> Parsed<Expr> {
        self.skip_space();
        if self.peek() != Some('{') {
            return Err(self.missing_brace());
        }
        self.position += 1;
        if let Some(mistake) = self.unknown_environment() {
            return Err(mistake);
        }
        self.position -= 1;
        let name = self.raw_text()?.trim().to_owned();
        let base = name.strip_suffix('*').unwrap_or(&name);
        let after_name = self.position;
        let mut columns = Vec::new();
        match base {
            "array" => {
                self.skip_space();
                if self.peek() != Some('{') {
                    self.position = after_name;
                    return Err(self.missing_columns());
                }
                self.command = (base.to_owned(), after_name);
                if self.is_strict {
                    self.position += 1;
                    columns = self.columns()?;
                } else {
                    columns = self
                        .raw_argument()?
                        .into_iter()
                        .filter_map(|character| match character {
                            'l' => Some(ColumnAlignment::Left),
                            'c' => Some(ColumnAlignment::Center),
                            'r' => Some(ColumnAlignment::Right),
                            _ => None,
                        })
                        .collect();
                }
            }
            "alignat" | "alignedat" => {
                self.skip_space();
                if self.peek() != Some('{') {
                    self.position = after_name;
                    return Err(self.missing_columns());
                }
                self.command = ("alignat".to_owned(), after_name);
                self.ignored_formula()?;
            }
            _ => {}
        }
        self.command = Default::default();
        if base == "equation" {
            let content = self.sequence(End::Equation)?;
            self.finish_environment(&name, End::Equation)?;
            return Ok(Expr::from_sequence(content));
        }
        let opening = if base == "array" {
            Before::RowStart
        } else {
            Before::Start
        };
        let rows = self.rows(End::Cell, opening)?;
        self.finish_environment(&name, End::Cell)?;
        let fenced = |open: &str, close: &str, rows| {
            Expr::Delimited(open.into(), vec![array(rows, Vec::new())], close.into())
        };
        Ok(match base {
            "array" => array(rows, columns),
            "matrix" | "smallmatrix" | "gather" | "gathered" | "multline" => {
                array(rows, Vec::new())
            }
            "pmatrix" => fenced("(", ")", rows),
            "bmatrix" => fenced("[", "]", rows),
            "Bmatrix" => fenced("{", "}", rows),
            "vmatrix" => fenced("∣", "∣", rows),
            "Vmatrix" => fenced("∥", "∥", rows),
            "cases" => {
                // The first row sets the columns.
                let width = rows.first().map_or(0, Vec::len);
                Expr::Delimited(
                    "{".into(),
                    vec![array(rows, vec![ColumnAlignment::Left; width])],
                    String::new(),
                )
            }
            "align" | "aligned" | "split" | "alignat" | "alignedat" => {
                let columns = repeated(&rows, &[ColumnAlignment::Right, ColumnAlignment::Left]);
                array(rows, columns)
            }
            "flalign" => {
                let columns = repeated(&rows, &[ColumnAlignment::Left, ColumnAlignment::Right]);
                array(rows, columns)
            }
            "eqnarray" => {
                let pattern = [
                    ColumnAlignment::Right,
                    ColumnAlignment::Center,
                    ColumnAlignment::Left,
                ];
                let columns = repeated(&rows, &pattern);
                array(rows, columns)
            }
            _ => return Err(format!("unsupported TeX environment {name}").into()),
        })
    }

    fn finish_environment(&mut self, name: &str, end: End) -> Parsed<()> {
        self.skip_space();
        match self.peek_command().as_deref() {
            Some("end") => {
                if let Some(mistake) = self.wrong_end(name) {
                    return Err(mistake);
                }
                self.position += "\\end".len();
                self.raw_argument().map(|_| ())
            }
            Some("\\" | "cr") if end == End::Equation => Err(self.line_break()),
            Some(_) => Err(format!("unclosed TeX environment {name}").into()),
            None => Err(self.unexpected_in(end, self.before_end)),
        }
    }
}

/// A lone operator in braces still joins its neighbors.
fn keep_lone_operator(sequence: &mut [Expr]) {
    let symbols = CHARACTERS
        .iter()
        .map(|(_, symbol, meaning)| (*symbol, *meaning));
    let commands = COMMANDS
        .iter()
        .chain(unicode_math::COMMANDS)
        .map(|(_, symbol, meaning)| (*symbol, *meaning));
    if let [Expr::Symbol(class @ Class::Ordinary, text)] = sequence
        && symbols
            .chain(commands)
            .any(|(symbol, meaning)| symbol == text && meaning == Meaning::Symbol(Class::Binary))
    {
        *class = Class::Binary;
    }
}

/// Append the body of a macro with its arguments, up to `room` characters.
fn fill(
    body: &[char],
    arguments: &[Vec<char>],
    room: usize,
    expansion: &mut Vec<char>,
) -> Parsed<()> {
    let mut body = body.iter();
    while let Some(character) = body.next() {
        let next = if *character == '#' {
            body.next()
                .and_then(|digit| digit.to_digit(10))
                .and_then(|number| arguments.get((number as usize).checked_sub(1)?))
                .ok_or_else(|| "invalid parameter in TeX macro".to_owned())?
                .as_slice()
        } else {
            std::slice::from_ref(character)
        };
        // Look before the copy: a body can name a long argument very often.
        if expansion.len() + next.len() > room {
            return Err("TeX source exceeds the math conversion size limit".into());
        }
        expansion.extend_from_slice(next);
    }
    Ok(())
}

/// Braces around all of the content group nothing more than the fence.
fn ungroup(content: &mut Vec<Expr>) {
    while let [Expr::Group(inner)] = content.as_mut_slice() {
        *content = std::mem::take(inner);
    }
}

/// The place after any space at `index`.
fn after_space(source: &[char], index: usize) -> usize {
    let spaces = source[index..]
        .iter()
        .take_while(|character| character.is_whitespace())
        .count();
    index + spaces
}

/// The alignments of a pattern, repeated for every column that the rows use.
fn repeated(rows: &[Vec<Vec<Expr>>], pattern: &[ColumnAlignment]) -> Vec<ColumnAlignment> {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    pattern.iter().copied().cycle().take(width).collect()
}

/// Columns that are pairs of right and left stand close to each other.
fn array(rows: Vec<Vec<Vec<Expr>>>, mut columns: Vec<ColumnAlignment>) -> Expr {
    // `*{9999}{c}` is short, so do not keep what no row uses.
    const SOME_COLUMNS: usize = 100;
    let is_pair =
        |pair: &[ColumnAlignment]| matches!(pair, [ColumnAlignment::Right, ColumnAlignment::Left]);
    let aligned = !columns.is_empty() && columns.chunks(2).all(is_pair);
    if columns.len() > SOME_COLUMNS {
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        columns.truncate(width.max(SOME_COLUMNS));
        columns.shrink_to_fit();
    }
    Expr::Array(Array {
        aligned,
        columns,
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::fill;
    use crate::linear_time::assert_linear;

    /// `count` different names of commands that TeX does not have.
    fn names(count: usize) -> impl Iterator<Item = String> {
        (0..count).map(|index| {
            let digits = format!("{index:06}");
            let letters = digits.bytes().map(|digit| char::from(digit - b'0' + b'g'));
            format!("zz{}", letters.collect::<String>())
        })
    }

    #[test]
    fn many_definitions_and_commands_take_linear_time() {
        // Text before the definitions leaves them to the lenient reading.
        for before in ["", "y"] {
            for command in ["\\alpha ", "\\\"\\alpha "] {
                let name = format!("{before:?} and {command:?}");
                let limit = std::time::Duration::from_secs(4);
                assert_linear(&name, 24_000, limit, |size| {
                    let definitions =
                        names(size).map(|name| format!("\\newcommand{{\\{name}}}{{x}}"));
                    let source = definitions.collect::<String>() + &command.repeat(size);
                    super::parse(&format!("{before}{source}")).ok();
                });
            }
        }
    }

    #[test]
    fn the_last_definition_of_a_name_counts() {
        let read = |source: &str| format!("{:?}", super::parse(source).unwrap());
        let twice = r"y\newcommand{\zz}{a}\newcommand{\zz}{b}\zz";
        assert_eq!(read(twice), read("yb"));
        // What follows a bar without its partner is read again.
        let again = r"y\newcommand{\zz}{a}\lVert\newcommand{\zz}{b}\zz";
        assert_eq!(read(again), read(r"y\lVert b"));
    }

    /// The sizes are such that a text that is built in full fits into memory.
    #[test]
    fn a_long_argument_of_a_macro_is_not_copied_beyond_the_limit() {
        let body: Vec<char> = "#1".repeat(2_000).chars().collect();
        let mut expansion = Vec::new();
        assert!(fill(&body, &[vec!['x'; 5_000]], 20_000, &mut expansion).is_err());
        assert!(expansion.len() <= 20_000);
        let mut expansion = Vec::new();
        assert!(fill(&['a', '#', '1'], &[vec!['x'; 3]], 4, &mut expansion).is_ok());
        assert_eq!(expansion, ['a', 'x', 'x', 'x']);
    }
}
