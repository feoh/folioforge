//! Numbers, units and quantities of `siunitx` in a formula.
use super::super::TIMES;
use super::{Class, End, Expr, MAX_DEPTH, Nucleus, Parsed, Parser, Style};
use crate::latex::reader::{unit_constant, unit_symbol};

const UNIT_SPACE: Expr = Expr::Space(222);

fn upright(text: &str) -> Expr {
    Expr::Text(Style::Normal, text.to_owned())
}

fn times() -> Expr {
    Expr::Symbol(Class::Relation, TIMES.to_owned())
}

fn power(base: Expr, exponent: Expr) -> Expr {
    Expr::Script {
        base: Box::new(base),
        sub: None,
        sup: Some(Box::new(exponent)),
    }
}

/// The unit that one macro names.
fn unit_macro(name: &str) -> Option<Expr> {
    let symbol = match name {
        "per" => "/",
        // Formulas and text differ in these.
        "astronomicalunit" => "ua",
        "deca" | "deka" => "d",
        _ => {
            if let Some((base, index)) = unit_constant(name) {
                let letter = |text: &str| Expr::Text(Style::Italic, text.to_owned());
                return Some(match index {
                    "" => letter(base),
                    "0" => power(letter(base), Expr::Number("0".into())),
                    _ => power(letter(base), letter(index)),
                });
            }
            unit_symbol(name)?
        }
    };
    Some(upright(symbol))
}

fn is_numeral(character: &char) -> bool {
    character.is_ascii_digit() || *character == '.'
}

fn numerals(source: &[char]) -> (String, &[char]) {
    let end = source
        .iter()
        .position(|character| !is_numeral(character))
        .unwrap_or(source.len());
    (source[..end].iter().collect(), &source[end..])
}

/// A signed number with its uncertainty at the front of the source.
fn signed_number(source: &[char]) -> Parsed<(Expr, &[char])> {
    let (sign, rest) = match source {
        ['-', rest @ ..] => ("−", rest),
        ['+', rest @ ..] => ("", rest),
        _ => ("", source),
    };
    let (digits, rest) = numerals(rest);
    if digits.is_empty() {
        return Err("missing digits in a TeX number".into());
    }
    let mut number = format!("{sign}{digits}");
    let ['(', rest @ ..] = rest else {
        return Ok((Expr::Number(number), rest));
    };
    let (uncertainty, rest) = numerals(rest);
    let [')', rest @ ..] = rest else {
        return Err("malformed uncertainty in a TeX number".into());
    };
    if uncertainty.is_empty() {
        return Err("empty uncertainty in a TeX number".into());
    }
    let decimals = digits
        .split_once('.')
        .map_or(0, |(_, decimals)| decimals.len());
    number.push_str("\u{a0}±\u{a0}");
    number.push_str(&spelled_uncertainty(&uncertainty, decimals));
    Ok((Expr::Number(number), rest))
}

/// The digits of an uncertainty stand for the last decimals of the number.
fn spelled_uncertainty(digits: &str, decimals: usize) -> String {
    if decimals == 0 {
        return digits.to_owned();
    }
    if let Some(zeros @ 1..) = decimals.checked_sub(digits.len()) {
        let digits = digits.trim_end_matches('0');
        return format!("0.{}{digits}", "0".repeat(zeros));
    }
    let (whole, part) = digits.split_at(digits.len() - decimals);
    match part.trim_end_matches('0') {
        "" => whole.to_owned(),
        part => format!("{whole}.{part}"),
    }
}

/// The argument of `\num`: numbers, products and powers of ten.
fn number(mut source: &[char]) -> Parsed<Expr> {
    let mut parts = Vec::new();
    while let [character, rest @ ..] = source {
        let start = source;
        source = rest;
        match character {
            ',' => parts.push(Expr::Number(".".into())),
            'x' => parts.push(times()),
            'i' => parts.push(Expr::Identifier("i".into())),
            'e' => {
                let (exponent, after) = signed_number(rest)?;
                parts.push(times());
                parts.push(power(Expr::Number("10".into()), exponent));
                source = after;
            }
            _ if character.is_whitespace() => {}
            '-' | '+' | '.' | '0'..='9' => {
                let (number, after) = signed_number(start)?;
                parts.push(number);
                source = after;
            }
            _ => return Err(format!("unexpected {character:?} in a TeX number").into()),
        }
    }
    Ok(Expr::from_sequence(parts))
}

/// A list of numbers with separators between them.
fn number_list(source: &[char]) -> Parsed<Expr> {
    let numbers: Vec<_> = source.split(|character| *character == ';').collect();
    let mut parts = Vec::new();
    for (index, source) in numbers.iter().enumerate() {
        if index > 0 {
            let is_last = index + 1 == numbers.len();
            parts.push(upright(if is_last { ", & " } else { ", " }));
        }
        parts.push(number(source)?);
    }
    Ok(Expr::from_sequence(parts))
}

/// Degrees, minutes and seconds. Pandoc drops what comes after them.
fn angle(source: &[char]) -> Parsed<Expr> {
    let mut parts = Vec::new();
    for (index, source) in source.split(|character| *character == ';').enumerate() {
        let value = number(source)?;
        if let Some(mark) = ["°", "′", "″"].get(index)
            && !value.sequence().is_empty()
        {
            parts.extend([value, upright(mark)]);
        }
    }
    Ok(Expr::Group(parts))
}

/// A value with what stands before and after it, spread into `parts`.
fn push_value(parts: &mut Vec<Expr>, prefix: Option<Expr>, value: Expr, unit: Option<Expr>) {
    if let Some(prefix) = prefix {
        parts.extend([prefix, UNIT_SPACE]);
    }
    parts.push(value);
    if let Some(unit) = unit {
        parts.extend([UNIT_SPACE, unit]);
    }
}

impl Parser {
    /// What a `siunitx` command whose name has been read stands for.
    pub(super) fn quantity(&mut self, name: &str) -> Parsed<Option<Expr>> {
        if matches!(name, "si" | "unit") {
            let command = self.command.clone();
            let unit = self.unit_argument()?;
            self.command = command;
            return unit.map(Some).ok_or_else(|| self.missing_brace());
        }
        if !matches!(
            name,
            "SI" | "qty" | "SIrange" | "qtyrange" | "num" | "numrange" | "numlist" | "ang"
        ) {
            return Ok(None);
        }
        // The settings do not change what Pandoc writes.
        while self.optional_argument()?.is_some() {}
        let source = self.raw_argument()?;
        let quantity = match name {
            "num" => number(&source)?,
            "numlist" => number_list(&source)?,
            "ang" => angle(&source)?,
            "SI" | "qty" => {
                let value = number(&source)?;
                let prefix = self
                    .optional_argument()?
                    .map(Expr::from_sequence)
                    .filter(|prefix| !prefix.sequence().is_empty());
                let unit = self.unit_argument()?;
                let mut parts = Vec::new();
                push_value(&mut parts, prefix, value, unit);
                Expr::Group(parts)
            }
            _ => self.range(number(&source)?, name != "numrange")?,
        };
        Ok(Some(quantity))
    }

    /// The rest of a range whose first number has been read.
    fn range(&mut self, from: Expr, has_unit: bool) -> Parsed<Expr> {
        let before_from = self.range_prefix()?;
        let to = number(&self.raw_argument()?)?;
        let before_to = self.range_prefix()?;
        let unit = if has_unit {
            // The unit is written twice, which would double with every level.
            if self.in_range_unit {
                return Err("a range in the unit of a TeX range".into());
            }
            self.in_range_unit = true;
            let unit = self.unit_argument();
            self.in_range_unit = false;
            unit?
        } else {
            None
        };
        let mut parts = Vec::new();
        push_value(&mut parts, before_from, from, unit.clone());
        parts.push(upright("–"));
        push_value(&mut parts, before_to, to, unit);
        Ok(Expr::Group(parts))
    }

    fn range_prefix(&mut self) -> Parsed<Option<Expr>> {
        match self.optional_argument()? {
            Some(prefix) if prefix.is_empty() => Err("empty prefix in a TeX range".into()),
            prefix => Ok(prefix.map(Expr::from_sequence)),
        }
    }

    /// A unit in braces, or a single one without them, if there is any.
    fn unit_argument(&mut self) -> Parsed<Option<Expr>> {
        self.skip_space();
        if self.eat('{') {
            let unit = self.braced_until(End::Unit)?;
            return Ok(Some(Expr::from_sequence(unit)));
        }
        let start = self.position;
        let powers = self.unit_powers();
        let unit = self.unit_after(&powers)?;
        if unit.is_none() {
            self.position = start;
        }
        Ok(unit)
    }

    /// Append the unit at the cursor, if one stands there.
    pub(super) fn unit(&mut self, sequence: &mut Vec<Expr>) -> Parsed<bool> {
        let start = self.position;
        let powers = self.unit_powers();
        if let Some(unit) = self.unit_after(&powers)? {
            sequence.push(unit);
            return Ok(true);
        }
        self.position = start;
        // `\square` without a unit is a symbol. All but the last of a run are
        // read here, so that the run is not searched again for each of them.
        for _ in 1..powers.len() {
            self.item(sequence)?;
        }
        Ok(powers.len() > 1)
    }

    /// The name of a command that no macro replaces.
    fn peek_unit_command(&mut self) -> Option<String> {
        self.skip_space();
        self.peek_command()
            .filter(|name| self.macros.iter().all(|entry| entry.name != *name))
    }

    /// The powers named before a unit.
    fn unit_powers(&mut self) -> Vec<&'static str> {
        let mut powers = Vec::new();
        while let Some(name) = self.peek_unit_command() {
            powers.push(match name.as_str() {
                "square" => "2",
                "cubic" => "3",
                _ => break,
            });
            self.eat_command(&name);
        }
        powers
    }

    /// One unit macro with the power named after it and those before it.
    fn unit_after(&mut self, powers: &[&str]) -> Parsed<Option<Expr>> {
        let Some(name) = self.peek_unit_command() else {
            return Ok(None);
        };
        let Some(mut unit) = unit_macro(&name) else {
            return Ok(None);
        };
        if self.depth + powers.len() >= MAX_DEPTH {
            return Err("TeX unit exceeds the nesting limit".into());
        }
        self.eat_command(&name);
        let suffix = self.peek_unit_command();
        let number = |digit: &str| Expr::Number(digit.to_owned());
        let exponent = match suffix.as_deref() {
            Some(name @ "squared") if self.eat_command(name) => Some(number("2")),
            Some(name @ "cubed") if self.eat_command(name) => Some(number("3")),
            Some(name @ "tothe") if self.eat_command(name) => {
                let exponent = Nucleus::plain(self.argument()?);
                Some(self.scripts(exponent, false)?)
            }
            _ => None,
        };
        if let Some(exponent) = exponent {
            unit = power(unit, exponent);
        }
        for exponent in powers.iter().rev() {
            unit = power(unit, number(exponent));
        }
        Ok(Some(unit))
    }
}
