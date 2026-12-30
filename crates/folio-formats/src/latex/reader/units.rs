//! `siunitx` numbers, units and quantities.
use super::builder::{Inlines, string};
use super::parser::{Parsed, Parser};
use super::tokens::{Kind, Token};
use folio_core::model::Inline;

const NO_BREAK: &str = "\u{a0}";

/// Unit macros and what they print, sorted for binary search. `prefix*` marks
/// a prefix that joins the unit after it.
const UNITS: &[(&str, &str)] = &[
    ("A", "A"),
    ("F", "F"),
    ("GHz", "GHz"),
    ("GPa", "GPa"),
    ("GW", "GW"),
    ("GeV", "GeV"),
    ("Hz", "Hz"),
    ("J", "J"),
    ("K", "K"),
    ("L", "L"),
    ("MHz", "MHz"),
    ("MN", "MN"),
    ("MPa", "MPa"),
    ("MW", "MW"),
    ("MeV", "MeV"),
    ("Mohm", "MΩ"),
    ("N", "N"),
    ("Pa", "Pa"),
    ("THz", "THz"),
    ("TeV", "TeV"),
    ("V", "V"),
    ("W", "W"),
    ("ampere", "A"),
    ("amu", "u"),
    ("angstrom", "Å"),
    ("arcmin", "′"),
    ("arcminute", "′"),
    ("arcsecond", "″"),
    ("as", "as"),
    ("astronomicalunit", "au"),
    ("atomicmassunit", "u"),
    ("bar", "bar"),
    ("barn", "b"),
    ("becquerel", "Bq"),
    ("bel", "B"),
    ("candela", "cd"),
    ("celsius", "°C"),
    ("cm", "cm"),
    ("coulomb", "C"),
    ("dB", "dB"),
    ("dalton", "Da"),
    ("day", "d"),
    ("decibel", "db"),
    ("degree", "°"),
    ("degreeCelsius", "°C"),
    ("dm", "dm"),
    ("eV", "eV"),
    ("electronvolt", "eV"),
    ("fF", "fF"),
    ("farad", "F"),
    ("fg", "fg"),
    ("fmol", "fmol"),
    ("fs", "fs"),
    ("g", "g"),
    ("gram", "g"),
    ("gray", "Gy"),
    ("hL", "hL"),
    ("hectare", "ha"),
    ("henry", "H"),
    ("hertz", "Hz"),
    ("hl", "hl"),
    ("hour", "h"),
    ("joule", "J"),
    ("kA", "kA"),
    ("kHz", "kHz"),
    ("kJ", "kJ"),
    ("kN", "kN"),
    ("kPa", "kPa"),
    ("kV", "kV"),
    ("kW", "kW"),
    ("kWh", "kWh"),
    ("katal", "kat"),
    ("keV", "keV"),
    ("kelvin", "K"),
    ("kg", "kg"),
    ("kilogram", "kg"),
    ("km", "km"),
    ("kmol", "kmol"),
    ("knot", "kn"),
    ("kohm", "kΩ"),
    ("l", "l"),
    ("liter", "L"),
    ("litre", "l"),
    ("lumen", "lm"),
    ("lux", "lx"),
    ("m", "m"),
    ("mA", "mA"),
    ("mHz", "mHz"),
    ("mJ", "mJ"),
    ("mL", "mL"),
    ("mN", "mN"),
    ("mV", "mV"),
    ("mW", "mW"),
    ("meV", "meV"),
    ("meter", "m"),
    ("metre", "m"),
    ("mg", "mg"),
    ("minute", "min"),
    ("ml", "ml"),
    ("mm", "mm"),
    ("mmHg", "mmHg"),
    ("mmol", "mmol"),
    ("mohm", "mΩ"),
    ("mol", "mol"),
    ("mole", "mol"),
    ("ms", "ms"),
    ("nA", "nA"),
    ("nV", "nV"),
    ("nauticalmile", "M"),
    ("neper", "Np"),
    ("newton", "N"),
    ("ng", "ng"),
    ("nm", "nm"),
    ("nmol", "nmol"),
    ("ns", "ns"),
    ("ohm", "Ω"),
    ("pA", "pA"),
    ("pF", "pF"),
    ("pV", "pV"),
    ("pascal", "Pa"),
    ("percent", "%"),
    ("pg", "pg"),
    ("pm", "pm"),
    ("pmol", "pmol"),
    ("ps", "ps"),
    ("radian", "rad"),
    ("s", "s"),
    ("second", "s"),
    ("siemens", "S"),
    ("sievert", "Sv"),
    ("steradian", "sr"),
    ("tesla", "T"),
    ("tonne", "t"),
    ("uA", "μA"),
    ("uJ", "μJ"),
    ("uL", "μL"),
    ("uV", "μV"),
    ("uW", "μW"),
    ("ug", "μg"),
    ("ul", "μl"),
    ("um", "μm"),
    ("umol", "μmol"),
    ("us", "μs"),
    ("volt", "V"),
    ("watt", "W"),
    ("weber", "Wb"),
];

/// What a unit macro prints.
pub(super) fn unit_symbol(name: &str) -> Option<&'static str> {
    let index = UNITS.binary_search_by(|(unit, _)| (*unit).cmp(name)).ok()?;
    Some(UNITS[index].1)
}

pub(super) fn prefix(name: &str) -> Option<&'static str> {
    Some(match name {
        "yocto" => "y",
        "zepto" => "z",
        "atto" => "a",
        "femto" => "f",
        "pico" => "p",
        "nano" => "n",
        "micro" => "μ",
        "milli" => "m",
        "centi" => "c",
        "deci" => "d",
        "deca" | "deka" => "da",
        "hecto" => "h",
        "kilo" => "k",
        "mega" => "M",
        "giga" => "G",
        "tera" => "T",
        "peta" => "P",
        "exa" => "E",
        "zetta" => "Z",
        "yotta" => "Y",
        _ => return None,
    })
}

/// Natural units, which print as symbols of physical constants.
pub(super) fn constant(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "bohr" => ("a", "0"),
        "clight" => ("c", "0"),
        "electronmass" => ("m", "e"),
        "elementarycharge" => ("e", ""),
        "hartree" => ("E", "h"),
        "planckbar" => ("ℏ", ""),
        _ => return None,
    })
}

pub(super) fn is_quantity(name: &str) -> bool {
    matches!(
        name,
        "SI" | "qty"
            | "si"
            | "unit"
            | "num"
            | "numlist"
            | "numrange"
            | "SIlist"
            | "qtylist"
            | "SIrange"
            | "qtyrange"
            | "ang"
    )
}

impl Parser<'_> {
    /// A `siunitx` command at the front of the input.
    pub(super) fn quantity(&mut self, name: &str) -> Parsed<Option<Vec<Inline>>> {
        if !is_quantity(name) {
            return Ok(None);
        }
        self.next_raw()?;
        self.option_tokens()?;
        let mut out = Inlines::default();
        match name {
            "SI" | "qty" => {
                let value = self.number_argument()?;
                // `\SI{1}[\$]{...}` puts a unit before the number.
                if let Some(tokens) = self.option_tokens()? {
                    out.append(self.unit(tokens)?);
                    out.text(NO_BREAK);
                }
                out.append(value);
                append_unit(&mut out, self.unit_argument()?);
            }
            "si" | "unit" => out.append(self.unit_argument()?),
            "num" => out.append(self.number_argument()?),
            "numlist" | "SIlist" | "qtylist" => {
                let values = self.group_text()?;
                let unit = if name == "numlist" {
                    Vec::new()
                } else {
                    self.unit_argument()?
                };
                let values: Vec<&str> = values.split(';').collect();
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        out.text(",");
                        out.push(Inline::Space);
                    }
                    if index > 0 && index + 1 == values.len() {
                        out.text("&");
                        out.push(Inline::Space);
                    }
                    out.append(number(value));
                    append_unit(&mut out, unit.clone());
                }
            }
            "numrange" | "SIrange" | "qtyrange" => {
                let from = self.number_argument()?;
                let to = self.number_argument()?;
                let unit = if name == "numrange" {
                    Vec::new()
                } else {
                    self.unit_argument()?
                };
                out.append(from);
                append_unit(&mut out, unit.clone());
                out.text("–");
                out.append(to);
                append_unit(&mut out, unit);
            }
            _ => {
                let angle = self.group_text()?;
                for (value, mark) in angle.split(';').zip(["°", "′", "″"]) {
                    if !value.trim().is_empty() {
                        out.text(value.trim());
                        out.text(mark);
                    }
                }
            }
        }
        Ok(Some(out.0))
    }

    fn number_argument(&mut self) -> Parsed<Vec<Inline>> {
        let text = self.group_text()?;
        Ok(number(&text))
    }

    fn unit_argument(&mut self) -> Parsed<Vec<Inline>> {
        self.skip_spaces()?;
        let tokens = if self.peek_is('{')? {
            self.group_tokens()?
        } else {
            vec![self.single_token()?]
        };
        self.unit(tokens)
    }

    fn unit(&mut self, tokens: Vec<Token>) -> Parsed<Vec<Inline>> {
        let scope = self.group_scope();
        self.parse_tokens(tokens, scope, |parser| {
            let mut out = Inlines::default();
            let mut first = true;
            // Set by `\per`, `\square` and prefixes for the unit after them.
            let mut inverse = false;
            let mut power = None::<String>;
            let mut prefixes = String::new();
            while let Some(token) = parser.next()? {
                let name = parser.name(token).to_owned();
                if token.kind != Kind::Control {
                    match token.text(&parser.text) {
                        "^" => {
                            let exponent = if parser.peek_is('{')? {
                                parser.group_text()?
                            } else {
                                let token = parser.single_token()?;
                                token.text(&parser.text).to_owned()
                            };
                            out.push(superscript(&exponent));
                        }
                        "." | "~" => {
                            out.text(NO_BREAK);
                            first = true;
                        }
                        "{" | "}" => {}
                        _ if matches!(token.kind, Kind::Space | Kind::Newline) => {}
                        text => {
                            if !first && token.kind == Kind::Word && !joins(&out) {
                                out.text(NO_BREAK);
                            }
                            out.text(text);
                            first = false;
                        }
                    }
                    continue;
                }
                match name.as_str() {
                    "per" if !first => {
                        inverse = true;
                        continue;
                    }
                    "square" => power = Some("2".to_owned()),
                    "cubic" => power = Some("3".to_owned()),
                    _ => {
                        if let Some(prefix) = prefix(&name) {
                            prefixes.push_str(prefix);
                            continue;
                        }
                        if !first {
                            out.text(NO_BREAK);
                        }
                        first = false;
                        out.text(&std::mem::take(&mut prefixes));
                        if let Some(symbol) = unit_symbol(&name) {
                            out.text(symbol);
                        } else if let Some((base, subscript)) = constant(&name) {
                            out.push(Inline::Emph(vec![string(base)]));
                            if !subscript.is_empty() {
                                out.push(Inline::Subscript(vec![string(subscript)]));
                            }
                        } else if let Some(symbol) = super::names::symbol(&name) {
                            out.text(symbol);
                        } else if matches!(name.as_str(), "%" | "$" | "#" | "&") {
                            out.text(&name);
                        } else {
                            let ((), arguments) = parser.recorded(|parser| {
                                while parser.peek_is('{')? {
                                    parser.group_tokens()?;
                                }
                                Ok(())
                            })?;
                            if parser.extensions.raw_tex {
                                let source = format!("\\{name}{arguments}");
                                out.push(Inline::RawInline("latex".to_owned(), source));
                            }
                        }
                        let after = parser.peek_name()?;
                        let mut exponent = power.take();
                        match after.as_str() {
                            "squared" => exponent = Some("2".to_owned()),
                            "cubed" => exponent = Some("3".to_owned()),
                            "tothe" => {}
                            _ => {}
                        }
                        if matches!(after.as_str(), "squared" | "cubed" | "tothe") {
                            parser.next_raw()?;
                            if after == "tothe" {
                                exponent = Some(parser.group_text()?);
                            }
                        }
                        if inverse {
                            exponent = Some(format!("-{}", exponent.as_deref().unwrap_or("1")));
                            inverse = false;
                        }
                        if let Some(exponent) = exponent {
                            out.push(superscript(&exponent));
                        }
                        continue;
                    }
                }
            }
            Ok(out.0)
        })
    }
}

fn joins(out: &Inlines) -> bool {
    match out.0.last() {
        Some(Inline::Str(text)) => text.ends_with(['/', '\u{a0}']),
        _ => out.0.is_empty(),
    }
}

fn superscript(exponent: &str) -> Inline {
    Inline::Superscript(vec![string(exponent.trim().replace('-', "−"))])
}

fn append_unit(out: &mut Inlines, unit: Vec<Inline>) {
    if !unit.is_empty() {
        out.text(NO_BREAK);
        out.append(unit);
    }
}

/// A number with its uncertainty, product and exponent spelled out.
fn number(text: &str) -> Vec<Inline> {
    let mut out = Inlines::default();
    let mut rest = text;
    let mut start = true;
    let mut decimals = 0;
    while let Some(ch) = rest.chars().next() {
        rest = &rest[ch.len_utf8()..];
        let digits = rest.starts_with(|next: char| next.is_ascii_digit());
        match ch {
            '-' if start && (digits || rest.starts_with(['.', ','])) => out.text("−"),
            '+' if start && !rest.starts_with('-') => {}
            '+' if rest.starts_with('-') => {
                rest = rest[1..].trim_start();
                separator(&mut out, "±");
                start = true;
                decimals = 0;
                continue;
            }
            '\\' if rest.starts_with("pm") => {
                rest = rest[2..].trim_start();
                separator(&mut out, "±");
                start = true;
                decimals = 0;
                continue;
            }
            'x' => {
                rest = rest.trim_start();
                separator(&mut out, "×");
                start = true;
                decimals = 0;
                continue;
            }
            'e' if digits
                || rest
                    .strip_prefix(['-', '+'])
                    .is_some_and(|rest| rest.starts_with(|ch: char| ch.is_ascii_digit())) =>
            {
                let end = rest
                    .find(|ch: char| !ch.is_ascii_digit() && ch != '-' && ch != '+')
                    .unwrap_or(rest.len());
                separator(&mut out, "×");
                out.text("10");
                out.push(superscript(rest[..end].trim_start_matches('+')));
                rest = &rest[end..];
            }
            '(' if rest.contains(')') => {
                let (uncertainty, after) = rest.split_once(')').unwrap_or((rest, ""));
                rest = after;
                separator(&mut out, "±");
                out.text(&spelled_uncertainty(uncertainty.trim(), decimals));
            }
            '.' | ',' if start || digits => {
                if start {
                    out.text("0");
                }
                out.text(".");
                decimals = rest
                    .find(|ch: char| !ch.is_ascii_digit())
                    .unwrap_or(rest.len());
                out.text(&rest[..decimals]);
                rest = &rest[decimals..];
            }
            _ if ch.is_whitespace() => {
                if matches!(rest.trim_start().chars().next(), Some('x' | '+' | '\\')) {
                    rest = rest.trim_start();
                    continue;
                }
                out.push(Inline::Space);
                continue;
            }
            _ => out.push(string(ch)),
        }
        start = false;
    }
    out.trimmed()
}

/// The digits of an uncertainty stand for the last decimals of the number.
fn spelled_uncertainty(digits: &str, decimals: usize) -> String {
    if decimals == 0 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return digits.to_owned();
    }
    match decimals.checked_sub(digits.len()) {
        Some(0) => format!(".{digits}"),
        Some(zeros) => format!("0.{}{digits}", "0".repeat(zeros)),
        None => {
            let split = digits.len() - decimals;
            format!("{}.{}", &digits[..split], &digits[split..])
        }
    }
}

fn separator(out: &mut Inlines, sign: &str) {
    let content = super::builder::trim(std::mem::take(&mut out.0));
    out.0 = content;
    out.text(&format!("{NO_BREAK}{sign}{NO_BREAK}"));
}
