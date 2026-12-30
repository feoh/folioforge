//! Parser for the math subset of TeX.
mod siunitx;

use super::{
    Array, Class, ColumnAlignment, Expr, FractionKind, Limits, MAX_DEPTH, MAX_SOURCE_BYTES, Strike,
    Style, classes,
    symbols::{CHARACTERS, COMMANDS, Meaning},
    text_commands,
};
use crate::tiki::identifiers::is_letter;
use std::collections::BTreeSet;

type Parsed<T> = Result<T, String>;

const MAX_MACRO_EXPANSIONS: usize = 1_000;

pub(super) fn parse(source: &str) -> Parsed<Expr> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err("TeX source exceeds the math conversion size limit".into());
    }
    let mut parser = Parser {
        input: source.chars().collect(),
        position: 0,
        depth: 0,
        expansions: 0,
        macros: Vec::new(),
        open_norms: BTreeSet::new(),
        in_range_unit: false,
    };
    let sequence = parser.sequence(End::Input)?;
    Ok(Expr::from_sequence(sequence))
}

struct Macro {
    name: String,
    parameters: usize,
    body: Vec<char>,
}

struct Parser {
    input: Vec<char>,
    position: usize,
    depth: usize,
    expansions: usize,
    macros: Vec<Macro>,
    /// How much input follows each `\lVert` that is known to have no `\rVert`.
    /// Expanding a macro moves positions, but not these distances.
    open_norms: BTreeSet<usize>,
    /// Whether the unit of a range is being read.
    in_range_unit: bool,
}

/// Where a sequence stops. The terminator itself is left for the caller.
#[derive(Clone, Copy, Eq, PartialEq)]
enum End {
    Input,
    Brace,
    /// A brace too, in an argument that knows the units of `siunitx`.
    Unit,
    Right,
    Cell,
    Dollar,
    Norm,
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
        | Expr::Symbol(_, text)
        | Expr::Text(Style::Normal, text) => Some(text.clone()),
        Expr::Space(width) => Some(
            match width {
                ..0 => "\u{200a}",
                0..200 => "\u{2006}",
                200..240 => "\u{a0}",
                240..300 => "\u{2005}",
                _ => return None,
            }
            .to_owned(),
        ),
        Expr::Group(content) | Expr::Styled(Style::Normal, content) => all(content),
        _ => None,
    }
}

fn accent(name: &str) -> Option<(bool, &'static str)> {
    Some(match name {
        "acute" => (true, "\u{301}"),
        "grave" => (true, "\u{300}"),
        "breve" => (true, "\u{306}"),
        "check" | "widecheck" => (true, "\u{30c}"),
        "dot" => (true, "\u{307}"),
        "ddot" => (true, "\u{308}"),
        "dddot" => (true, "\u{20db}"),
        "ddddot" => (true, "\u{20dc}"),
        "mathring" => (true, "\u{30a}"),
        "vec" | "overrightarrow" => (true, "→"),
        "overleftarrow" => (true, "\u{20d6}"),
        "overleftrightarrow" => (true, "\u{20e1}"),
        "underleftarrow" => (true, "\u{20ee}"),
        "underrightarrow" => (true, "\u{20ef}"),
        "hat" | "widehat" => (true, "\u{302}"),
        "tilde" | "widetilde" => (true, "\u{303}"),
        "utilde" => (true, "\u{330}"),
        "bar" => (true, "\u{203e}"),
        "overline" => (true, "¯"),
        "underline" => (false, "_"),
        "overbrace" => (true, "⏞"),
        "underbrace" => (false, "⏟"),
        "overbracket" => (true, "⎴"),
        "underbracket" => (false, "⎵"),
        "overparen" => (true, "⏜"),
        "underparen" => (false, "⏝"),
        _ => return None,
    })
}

fn math_style(name: &str) -> Option<Style> {
    Some(match name {
        "mathrm" | "mathup" => Style::Normal,
        "mathbf" | "boldsymbol" | "bm" | "pmb" | "mathbold" | "symbf" => Style::Bold,
        "mathit" => Style::Italic,
        "mathbfit" => Style::BoldItalic,
        "mathtt" => Style::Monospace,
        "mathsf" => Style::SansSerif,
        "mathbb" | "mathds" => Style::DoubleStruck,
        "mathcal" | "mathscr" => Style::Script,
        "mathfrak" => Style::Fraktur,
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
        ":" | ">" | " " => 222,
        ";" | "thickspace" => 278,
        "!" | "negthinspace" => -167,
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

fn meaning(name: &str) -> Option<(&'static str, Meaning)> {
    COMMANDS
        .binary_search_by(|(command, _, _)| command.cmp(&name))
        .ok()
        .map(|index| (COMMANDS[index].1, COMMANDS[index].2))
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
        let letters: String = rest
            .iter()
            .take_while(|character| character.is_ascii_alphabetic())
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
        let mut sequence = Vec::new();
        let mut infix = None;
        loop {
            self.skip_space();
            let command = self.peek_command();
            let finished = match self.peek() {
                None => true,
                // `\substack` ends with the brace that closes its argument.
                // A `\left` group also ends at whatever ends the group around it.
                Some('}') => matches!(end, End::Brace | End::Unit | End::Cell | End::Right),
                Some('$') => end == End::Dollar,
                Some('&') => matches!(end, End::Cell | End::Right),
                _ => match command.as_deref() {
                    Some("right") => end == End::Right,
                    Some("rVert") => end == End::Norm,
                    Some("\\" | "end" | "cr") => matches!(end, End::Cell | End::Right),
                    _ => false,
                },
            };
            if finished {
                break;
            }
            if let Some(name @ ("over" | "choose" | "atop" | "brace" | "brack")) =
                command.as_deref()
            {
                if infix.is_some() {
                    return Err("ambiguous TeX fraction".into());
                }
                self.position += 1 + name.len();
                infix = Some((name.to_owned(), std::mem::take(&mut sequence)));
                continue;
            }
            if end == End::Unit && self.unit(&mut sequence)? {
                continue;
            }
            self.item(&mut sequence)?;
        }
        self.depth -= 1;
        settle_binary_operators(&mut sequence);
        let Some((name, mut numerator)) = infix else {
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

    /// Read one nucleus with its scripts and append it.
    fn item(&mut self, sequence: &mut Vec<Expr>) -> Parsed<()> {
        let is_bare = matches!(self.peek(), Some('^' | '_'));
        let base = if self.peek() == Some('\'') {
            // Primes after nothing stand for themselves.
            let mark = self.primes();
            Some(Nucleus::plain(Expr::Identifier(mark.into())))
        } else if is_bare {
            Some(Nucleus::plain(Expr::Identifier(String::new())))
        } else {
            self.nucleus()?
        };
        if let Some(base) = base {
            let mut expression = self.scripts(base)?;
            // Scripts on nothing are the base of those after them, once.
            if is_bare {
                expression = self.scripts(Nucleus::plain(expression))?;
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

    fn scripts(&mut self, nucleus: Nucleus) -> Parsed<Expr> {
        let mut limits = nucleus.limits;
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
                    self.position += 1;
                    sup = Some(Box::new(self.argument()?));
                }
                Some('_') if sub.is_none() => {
                    self.position += 1;
                    sub = Some(Box::new(self.argument()?));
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
        if self.depth >= MAX_DEPTH {
            return Err("TeX expression exceeds the nesting limit".into());
        }
        self.depth += 1;
        let argument = self.argument_token();
        self.depth -= 1;
        argument
    }

    fn argument_token(&mut self) -> Parsed<Expr> {
        self.skip_space();
        match self.peek() {
            Some('{') => {
                self.position += 1;
                self.braced().map(Expr::from_sequence)
            }
            Some(digit) if digit.is_ascii_digit() => {
                self.position += 1;
                Ok(Expr::Number(digit.to_string()))
            }
            None | Some('}' | '^' | '_' | '&' | '$') => Err("missing TeX argument".into()),
            _ => match self.nucleus()? {
                Some(nucleus) => Ok(nucleus.expression),
                None => self.argument(),
            },
        }
    }

    /// The rest of a group whose opening brace has been read.
    fn braced(&mut self) -> Parsed<Vec<Expr>> {
        self.braced_until(End::Brace)
    }

    fn braced_until(&mut self, end: End) -> Parsed<Vec<Expr>> {
        let mut sequence = self.sequence(end)?;
        if self.eat('}') {
            // A lone operator in braces still joins its neighbors.
            if let [Expr::Symbol(class @ Class::Ordinary, text)] = sequence.as_mut_slice()
                && CHARACTERS
                    .iter()
                    .map(|(_, symbol, meaning)| (symbol, meaning))
                    .chain(
                        COMMANDS
                            .iter()
                            .map(|(_, symbol, meaning)| (symbol, meaning)),
                    )
                    .any(|(symbol, meaning)| {
                        symbol == text && *meaning == Meaning::Symbol(Class::Binary)
                    })
            {
                *class = Class::Binary;
            }
            Ok(sequence)
        } else {
            Err("unclosed group in TeX".into())
        }
    }

    fn boxed_argument(&mut self) -> Parsed<Box<Expr>> {
        self.argument().map(Box::new)
    }

    /// The raw source of a braced argument.
    fn raw_argument(&mut self) -> Parsed<Vec<char>> {
        self.skip_space();
        if !self.eat('{') {
            return Err("missing braced TeX argument".into());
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
        Err("unclosed group in TeX".into())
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
        let mut sequence = Vec::new();
        loop {
            self.skip_space();
            if self.eat(']') {
                self.depth -= 1;
                settle_binary_operators(&mut sequence);
                return Ok(Some(sequence));
            }
            if self.peek().is_none() {
                return Err("unclosed optional TeX argument".into());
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
            '}' | '&' | '$' | '#' | '"' => {
                return Err(format!("unexpected {character:?} in TeX math"));
            }
            '~' => Expr::Space(222),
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
            return Err("incomplete TeX command".into());
        };
        self.position += 1 + name.chars().count();
        if let Some(index) = self.macros.iter().rposition(|entry| entry.name == name) {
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
            _ if text_commands::is_accent(&name) => self.accented_letter(&name),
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
                Expr::Root(index.map(Box::new), self.boxed_argument()?)
            }
            "left" => self.delimited()?,
            "middle" => match self.delimiter()? {
                Expr::Symbol(_, text) => Expr::Middle(text),
                _ => return Err("invalid TeX delimiter".into()),
            },
            "begin" => self.environment()?,
            "substack" => {
                self.skip_space();
                if !self.eat('{') {
                    return Err("missing braced TeX argument".into());
                }
                let rows = self.rows()?;
                if !self.eat('}') {
                    return Err("unclosed group in TeX".into());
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
            "operatorname" | "mathop" => {
                let limits = self.eat('*').then_some(Limits::Movable);
                let start = self.position;
                let mut text: String = self
                    .raw_argument()?
                    .into_iter()
                    .filter(|character| !character.is_whitespace())
                    .collect();
                if text.contains(['\\', '{', '}', '$', '^', '_', '~']) {
                    self.position = start;
                    let argument = self.argument()?;
                    // `\mathop{\sum}` stays the symbol that it was.
                    if name == "mathop" && matches!(argument, Expr::Symbol(..)) {
                        return Ok(Some(Nucleus {
                            expression: argument,
                            limits,
                        }));
                    }
                    text = operator_name(&argument).ok_or("unsupported operator name")?;
                }
                return Ok(Some(Nucleus {
                    expression: Expr::Function(text),
                    limits,
                }));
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
                match self.argument()? {
                    Expr::Symbol(_, text) | Expr::Identifier(text) => Expr::Symbol(class, text),
                    other => other,
                }
            }
            "bmod" | "mod" => {
                let modulus = self.argument()?;
                Expr::Group(vec![
                    Expr::Space(if name == "mod" { 444 } else { 222 }),
                    Expr::Function("mod".into()),
                    Expr::Space(222),
                    modulus,
                ])
            }
            "pmod" => {
                let modulus = self.argument()?;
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
                self.argument()?,
                Expr::Symbol(Class::Close, ")".into()),
            ]),
            "boxed" => Expr::Boxed(self.boxed_argument()?),
            "phantom" => Expr::Phantom(self.boxed_argument()?),
            "cancel" => Expr::Struck(Strike::Up, self.boxed_argument()?),
            "bcancel" => Expr::Struck(Strike::Down, self.boxed_argument()?),
            "xcancel" => Expr::Struck(Strike::Cross, self.boxed_argument()?),
            "ensuremath" => self.argument()?,
            // A link in a formula is its text.
            "hyperref" => {
                self.skip_space();
                if self.eat('[') {
                    while self.next().ok_or("missing end of the label")? != ']' {}
                    self.skip_space();
                }
                if self.peek() != Some('{') {
                    return Err("missing TeX argument".into());
                }
                self.argument()?
            }
            "medspace" => Expr::Symbol(Class::Ordinary, "\u{205f}".into()),
            "hspace" => Expr::Space(self.length()?),
            "mspace" => Expr::Space(self.math_units()?),
            "not" => self.negation()?,
            "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" | "nonumber"
            | "allowbreak" => return Ok(None),
            "color" | "label" | "tag" => {
                self.raw_argument()?;
                return Ok(None);
            }
            "newcommand" | "renewcommand" | "providecommand" => {
                self.define()?;
                return Ok(None);
            }
            _ => return Err(format!("unsupported TeX command \\{name}")),
        };
        Ok(Some(Nucleus::plain(expression)))
    }

    /// The character after a text accent, alone or in braces. Without one the
    /// name of the accent stands for itself.
    fn accented_letter(&mut self, name: &str) -> Expr {
        self.position = after_space(&self.input, self.position);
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
        Expr::Text(Style::Normal, text)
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
        self.macros.push(Macro {
            name,
            parameters,
            body,
        });
        Ok(())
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
        let mut body = self.macros[index].body.iter();
        while let Some(character) = body.next() {
            if *character != '#' {
                expansion.push(*character);
                continue;
            }
            let argument = body
                .next()
                .and_then(|digit| digit.to_digit(10))
                .and_then(|number| arguments.get((number as usize).checked_sub(1)?))
                .ok_or_else(|| "invalid parameter in TeX macro".to_owned())?;
            expansion.extend(argument);
        }
        if expansion.last().is_some_and(char::is_ascii_alphabetic) {
            expansion.push(' ');
        }
        if self.input.len() + expansion.len() > MAX_SOURCE_BYTES {
            return Err("TeX source exceeds the math conversion size limit".into());
        }
        self.input.splice(self.position..self.position, expansion);
        Ok(())
    }

    fn length(&mut self) -> Parsed<i32> {
        let text = self.raw_text()?;
        let text = text.trim();
        let split = text
            .find(|character: char| character.is_ascii_alphabetic())
            .unwrap_or(text.len());
        let (number, unit) = text.split_at(split);
        let number: f64 = number
            .trim()
            .parse()
            .map_err(|_| "invalid TeX length".to_owned())?;
        // Pandoc knows these units only.
        let per_unit = match unit {
            "em" => 1000.0,
            "pt" => 1000.0 / 12.0,
            "in" => 6000.0,
            "cm" => 50_000.0 / 21.0,
            _ => return Err("unsupported TeX length unit".into()),
        };
        Ok((number * per_unit).round().clamp(-1e6, 1e6) as i32)
    }

    /// The argument of `\\mspace`: a whole number of math units.
    fn math_units(&mut self) -> Parsed<i32> {
        let text = self.raw_text()?;
        text.strip_suffix("mu")
            .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|digits| digits.parse::<f64>().ok())
            .map(|units| (units * 1000.0 / 18.0).round().min(1e6) as i32)
            .ok_or_else(|| "unsupported TeX math space".to_owned())
    }

    fn negation(&mut self) -> Parsed<Expr> {
        self.skip_space();
        if self.peek() == Some('{') {
            return Err("cannot negate a TeX group".into());
        }
        match self.argument()? {
            Expr::Symbol(Class::Relation, text) => {
                Ok(Expr::Symbol(Class::Relation, negated(&text)))
            }
            Expr::Identifier(text) => Ok(Expr::Identifier(text + "\u{338}")),
            Expr::Number(text) => Ok(Expr::Number(text + "\u{338}")),
            _ => Err("no negated form of this TeX symbol".into()),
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
        self.raw_argument()?;
        let kind = if thickness.trim().starts_with('0') {
            FractionKind::NoLine
        } else {
            FractionKind::Normal
        };
        let fraction = self.fraction(kind)?;
        Ok(if open.is_empty() && close.is_empty() {
            fraction
        } else {
            Expr::Delimited(open, vec![fraction], close)
        })
    }

    /// A single delimiter symbol; `.` is not one.
    fn delimiter(&mut self) -> Parsed<Expr> {
        self.skip_space();
        let expression = if let Some(name) = self.peek_command() {
            self.position += 1 + name.chars().count();
            match meaning(&name) {
                // Pandoc takes none of the arrows here, nor these brackets.
                Some((text, Meaning::Symbol(class @ (Class::Open | Class::Close))))
                    if !matches!(text, "⟮" | "⟯" | "⌞" | "⌟") =>
                {
                    Expr::Symbol(class, text.into())
                }
                _ => return Err("invalid TeX delimiter".into()),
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
                    .ok_or_else(|| "invalid TeX delimiter".to_owned())?,
                None => return Err("missing TeX delimiter".into()),
            }
        };
        Ok(expression)
    }

    fn fence(&mut self) -> Parsed<String> {
        self.skip_space();
        if self.eat('.') {
            return Ok(String::new());
        }
        match self.delimiter()? {
            Expr::Symbol(Class::Open | Class::Close, text) => Ok(text),
            _ => Err("invalid TeX delimiter".into()),
        }
    }

    fn delimited(&mut self) -> Parsed<Expr> {
        let open = self.fence()?;
        let mut content = self.sequence(End::Right)?;
        // Braces around all of the content group nothing more than the fence.
        while let [Expr::Group(inner)] = content.as_mut_slice() {
            content = std::mem::take(inner);
        }
        // Without `\right` the group is closed by nothing.
        let close = if self.eat_command("right") {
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
        let distance = self.input.len() - start;
        if self.open_norms.contains(&distance) {
            return None;
        }
        if let Ok(content) = self.sequence(End::Norm)
            && self.eat_command("rVert")
        {
            return Some(Expr::Delimited("‖".into(), content, "‖".into()));
        }
        self.position = start;
        self.depth = depth;
        self.open_norms.insert(distance);
        None
    }

    fn rows(&mut self) -> Parsed<Vec<Vec<Vec<Expr>>>> {
        let mut rows = vec![Vec::new()];
        loop {
            self.skip_space();
            while self.eat_command("hline") {
                self.skip_space();
            }
            let mut cell = self.sequence(End::Cell)?;
            // Braces around all of a cell group nothing.
            while let [Expr::Group(inner)] = cell.as_mut_slice() {
                cell = std::mem::take(inner);
            }
            if let Some(row) = rows.last_mut() {
                row.push(cell);
            }
            if self.eat('&') {
                continue;
            }
            if self.eat_command("\\") || self.eat_command("cr") {
                self.skip_space();
                if self.peek() == Some('[') {
                    while self.next().is_some_and(|character| character != ']') {}
                }
                rows.push(Vec::new());
                continue;
            }
            return Ok(rows);
        }
    }

    fn environment(&mut self) -> Parsed<Expr> {
        let name = self.raw_text()?;
        let base = name.strip_suffix('*').unwrap_or(&name);
        let mut columns = Vec::new();
        match base {
            "array" => {
                self.skip_space();
                if self.peek() == Some('[') {
                    return Err("unsupported position of a TeX array".into());
                }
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
            "alignat" | "alignedat" => {
                self.raw_argument()?;
            }
            _ => {}
        }
        if base == "equation" {
            let content = self.sequence(End::Cell)?;
            self.finish_environment(&name)?;
            return Ok(Expr::from_sequence(content));
        }
        let rows = self.rows()?;
        self.finish_environment(&name)?;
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
            _ => return Err(format!("unsupported TeX environment {name}")),
        })
    }

    fn finish_environment(&mut self, name: &str) -> Parsed<()> {
        self.skip_space();
        if self.eat_command("end") && self.raw_text()? == name {
            Ok(())
        } else {
            Err(format!("unclosed TeX environment {name}"))
        }
    }

    fn text(&mut self, style: Style) -> Parsed<Expr> {
        self.skip_space();
        let source = match self.peek() {
            // A single character needs no braces.
            Some(character)
                if character.is_alphanumeric()
                    || character.is_ascii_punctuation()
                        && !matches!(character, '$' | '%' | '\\' | '{' | '}') =>
            {
                self.position += 1;
                vec![character]
            }
            _ => self.raw_argument()?,
        };
        let mut parts = Vec::new();
        let mut text = String::new();
        let mut index = 0;
        while let Some(character) = source.get(index).copied() {
            index += 1;
            let follows =
                |marks: &str| source[index..].starts_with(&marks.chars().collect::<Vec<_>>());
            match character {
                '$' => {
                    let length = source[index..]
                        .iter()
                        .position(|character| *character == '$')
                        .ok_or_else(|| "unclosed math in TeX text".to_owned())?;
                    if !text.is_empty() {
                        parts.push(Expr::Text(style, std::mem::take(&mut text)));
                    }
                    let mut inner = Parser {
                        input: source[index..index + length].to_vec(),
                        position: 0,
                        depth: self.depth + 1,
                        expansions: self.expansions,
                        macros: Vec::new(),
                        open_norms: BTreeSet::new(),
                        in_range_unit: self.in_range_unit,
                    };
                    parts.push(Expr::from_sequence(inner.sequence(End::Input)?));
                    index += length + 1;
                }
                '\\' => match source.get(index) {
                    Some(escaped @ ('_' | '&' | '%' | '$' | '#' | '{' | '}' | ' ')) => {
                        text.push(*escaped);
                        index = after_space(&source, index + 1);
                    }
                    Some(mark @ (',' | ';' | ':' | '>' | '!')) => {
                        if !text.is_empty() {
                            parts.push(Expr::Text(style, std::mem::take(&mut text)));
                        }
                        parts.push(Expr::Space(match mark {
                            ',' => 167,
                            ';' => 278,
                            '!' => -167,
                            _ => 222,
                        }));
                        index += 1;
                    }
                    _ => {
                        let letters = source[index..]
                            .iter()
                            .take_while(|character| character.is_ascii_alphabetic())
                            .count();
                        let end = index + letters.max(1);
                        let name: String = source[index..end.min(source.len())].iter().collect();
                        index = after_space(&source, end.min(source.len()));
                        if let Some(letter) = text_commands::letter(&name) {
                            text.push_str(letter);
                        } else if text_commands::is_accent(&name) {
                            let (base, length) = match &source[index..] {
                                ['{', base, '}', ..] => (*base, 3),
                                [base, ..] if !matches!(base, '{' | '\\') => (*base, 1),
                                _ => return Err("unsupported accent in TeX text".into()),
                            };
                            text.push_str(&text_commands::accented(&name, base));
                            index += length;
                        } else {
                            return Err("unsupported command in TeX text".into());
                        }
                    }
                },
                '-' if follows("--") => {
                    text.push('—');
                    index += 2;
                }
                '-' if follows("-") => {
                    text.push('–');
                    index += 1;
                }
                '`' if follows("`") => {
                    text.push('“');
                    index += 1;
                }
                '\'' if follows("'") => {
                    text.push('”');
                    index += 1;
                }
                '`' => text.push('‘'),
                '\'' => text.push('’'),
                '~' => text.push('\u{a0}'),
                '{' | '}' => {}
                character if character.is_whitespace() => {
                    if !text.ends_with(' ') {
                        text.push(' ');
                    }
                }
                character => text.push(character),
            }
        }
        if !text.is_empty() || parts.is_empty() {
            parts.push(Expr::Text(style, text));
        }
        Ok(Expr::from_sequence(parts))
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
fn array(rows: Vec<Vec<Vec<Expr>>>, columns: Vec<ColumnAlignment>) -> Expr {
    let is_pair =
        |pair: &[ColumnAlignment]| matches!(pair, [ColumnAlignment::Right, ColumnAlignment::Left]);
    Expr::Array(Array {
        aligned: !columns.is_empty() && columns.chunks(2).all(is_pair),
        columns,
        rows,
    })
}
