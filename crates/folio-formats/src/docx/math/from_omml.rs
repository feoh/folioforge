//! Reading Office math markup.
use super::{super::xml::Element, Expression, TextStyle, group, to_tex};

/// Names that stand for a function when they are a whole run.
const FUNCTIONS: [&str; 32] = [
    "Pr", "arccos", "arcsin", "arctan", "arg", "cos", "cosh", "cot", "coth", "csc", "deg", "det",
    "dim", "exp", "gcd", "hom", "inf", "ker", "lg", "lim", "liminf", "limsup", "ln", "log", "max",
    "min", "sec", "sin", "sinh", "sup", "tan", "tanh",
];

pub(in super::super) fn omml_to_tex(formulas: &[&Element]) -> String {
    let mut expressions = Vec::new();
    for formula in formulas {
        read_children(formula, &mut expressions);
    }
    to_tex::write(&expressions)
}

fn read_children(element: &Element, output: &mut Vec<Expression>) {
    for child in element.elements() {
        read_element(child, output);
    }
}

fn argument(element: &Element, name: &str) -> Option<Box<Expression>> {
    let child = element.child(name)?;
    let mut expressions = Vec::new();
    read_children(child, &mut expressions);
    Some(Box::new(group(expressions)))
}

fn property<'a>(element: &'a Element, properties: &str, name: &str) -> Option<&'a str> {
    element.path(&[properties, name])?.attr("m:val")
}

fn mark(value: Option<&str>, default: char) -> Option<char> {
    match value {
        Some(value) => value.chars().next(),
        None => Some(default),
    }
}

/// Read one element; malformed ones contribute nothing.
fn read_element(element: &Element, output: &mut Vec<Expression>) {
    if let Some(expression) = structure(element) {
        output.push(expression);
        return;
    }
    match element.name.as_str() {
        "m:r" => read_run(element, output),
        "m:e" | "m:oMath" | "w:ins" | "w:moveTo" | "w:smartTag" => read_children(element, output),
        "w:r" => {}
        "m:box" => {
            if let Some(content) = element.child("m:e") {
                read_children(content, output);
            }
        }
        "m:nary" => {
            let operator = match property(element, "m:naryPr", "m:chr") {
                Some(value) => value.chars().next(),
                None => Some('∫'),
            };
            let (Some(sub), Some(sup)) = (argument(element, "m:sub"), argument(element, "m:sup"))
            else {
                return;
            };
            let base = operator.map_or_else(|| group(vec![]), Expression::Character);
            output.push(Expression::Script(
                Some(Box::new(base)),
                Some(sub),
                Some(sup),
            ));
            if let Some(content) = argument(element, "m:e") {
                output.push(*content);
            }
        }
        "m:sPre" => {
            let (Some(sub), Some(sup), Some(base)) = (
                argument(element, "m:sub"),
                argument(element, "m:sup"),
                argument(element, "m:e"),
            ) else {
                return;
            };
            output.push(Expression::Script(None, Some(sub), Some(sup)));
            output.push(*base);
        }
        "m:func" => {
            for part in ["m:fName", "m:e"] {
                if let Some(part) = argument(element, part) {
                    output.push(*part);
                }
            }
        }
        _ => {}
    }
}

fn structure(element: &Element) -> Option<Expression> {
    let get = |name: &str| argument(element, name);
    Some(match element.name.as_str() {
        "m:f" => {
            let (top, bottom) = (get("m:num")?, get("m:den")?);
            if property(element, "m:fPr", "m:type") == Some("noBar") {
                Expression::Binomial(top, bottom)
            } else {
                Expression::Fraction(top, bottom)
            }
        }
        "m:sSup" => Expression::Script(Some(get("m:e")?), None, Some(get("m:sup")?)),
        "m:sSub" => Expression::Script(Some(get("m:e")?), Some(get("m:sub")?), None),
        "m:sSubSup" => {
            Expression::Script(Some(get("m:e")?), Some(get("m:sub")?), Some(get("m:sup")?))
        }
        "m:rad" => {
            let degree = get("m:deg").filter(
                |degree| !matches!(&**degree, Expression::Group(parts) if parts.is_empty()),
            );
            Expression::Root(degree, get("m:e")?)
        }
        "m:limLow" => Expression::Under(get("m:e")?, get("m:lim")?),
        "m:limUpp" => Expression::Over(get("m:e")?, get("m:lim")?),
        "m:acc" => Expression::Accent(
            mark(property(element, "m:accPr", "m:chr"), '\u{302}'),
            get("m:e")?,
        ),
        "m:bar" => {
            if property(element, "m:barPr", "m:pos") == Some("top") {
                Expression::Overline(get("m:e")?)
            } else {
                Expression::Underline(get("m:e")?)
            }
        }
        "m:groupChr" => {
            let on_top = property(element, "m:groupChrPr", "m:pos") == Some("top");
            let default = if on_top { '\u{fe37}' } else { '\u{fe38}' };
            let character = mark(property(element, "m:groupChrPr", "m:chr"), default);
            if on_top {
                Expression::Accent(character, get("m:e")?)
            } else {
                let base = character.map_or_else(|| group(vec![]), Expression::Character);
                Expression::Over(Box::new(base), get("m:e")?)
            }
        }
        "m:d" => Expression::Delimited {
            open: mark(property(element, "m:dPr", "m:begChr"), '('),
            separator: mark(property(element, "m:dPr", "m:sepChr"), '|'),
            close: mark(property(element, "m:dPr", "m:endChr"), ')'),
            parts: element
                .elements()
                .filter(|child| child.name == "m:e")
                .map(|part| {
                    let mut expressions = Vec::new();
                    read_children(part, &mut expressions);
                    Expression::Group(expressions)
                })
                .collect(),
        },
        "m:m" => Expression::Matrix(
            element
                .elements()
                .filter(|child| child.name == "m:mr")
                .map(|row| {
                    row.elements()
                        .filter(|child| child.name == "m:e")
                        .map(|cell| {
                            let mut expressions = Vec::new();
                            read_children(cell, &mut expressions);
                            Expression::Group(expressions)
                        })
                        .collect()
                })
                .collect(),
        ),
        "m:eqArr" => Expression::Aligned(
            element
                .elements()
                .filter(|child| child.name == "m:e")
                .map(|row| {
                    let mut expressions = Vec::new();
                    read_children(row, &mut expressions);
                    expressions
                        .split(|expression| *expression == Expression::Character('&'))
                        .map(|cell| Expression::Group(cell.to_vec()))
                        .collect()
                })
                .collect(),
        ),
        "m:borderBox" => Expression::Boxed(get("m:e")?),
        "m:phant" => Expression::Phantom(get("m:e")?),
        _ => return None,
    })
}

fn text_style(properties: &Element) -> Option<TextStyle> {
    let value = |name: &str| properties.child(name).and_then(|child| child.attr("m:val"));
    let script = value("m:scr");
    let by_script = match script {
        Some("script") => Some(TextStyle::Script),
        Some("fraktur") => Some(TextStyle::Fraktur),
        Some("double-struck") => Some(TextStyle::DoubleStruck),
        Some("sans-serif") => Some(TextStyle::SansSerif),
        Some("monospace") => Some(TextStyle::Monospace),
        _ => None,
    };
    match value("m:sty") {
        Some("b") => match by_script {
            Some(TextStyle::Script | TextStyle::Fraktur) => by_script,
            _ => Some(TextStyle::Bold),
        },
        Some("i") => match by_script {
            Some(TextStyle::SansSerif) => by_script,
            _ => Some(TextStyle::Italic),
        },
        Some("bi") => match by_script {
            Some(TextStyle::SansSerif) | None => Some(TextStyle::Bold),
            _ => by_script,
        },
        _ => by_script,
    }
}

fn read_run(run: &Element, output: &mut Vec<Expression>) {
    let mut text = String::new();
    for child in run.elements() {
        match child.name.as_str() {
            "m:t" | "w:t" => text.push_str(&child.text()),
            "w:br" => text.push('\n'),
            "w:tab" => text.push('\t'),
            "w:sym" => text.push_str(&super::super::reader::run_text(&child.name, child, None)),
            _ => {}
        }
    }
    let properties = run.child("m:rPr");
    let is_text = properties.is_some_and(|properties| {
        ["m:nor", "m:lit"].iter().any(|name| {
            properties
                .child(name)
                .is_some_and(|flag| !matches!(flag.attr("m:val"), Some("0" | "false" | "off")))
        })
    });
    if is_text {
        output.push(Expression::Text(text));
        return;
    }
    let mut expressions = characters(&text);
    match properties.and_then(text_style) {
        Some(style) => output.push(Expression::Styled(style, expressions)),
        None => output.append(&mut expressions),
    }
}

/// Split plain text into numbers, function names and single characters.
fn characters(text: &str) -> Vec<Expression> {
    if FUNCTIONS.contains(&text) {
        return vec![Expression::Function(text.to_owned())];
    }
    if !text.is_empty() && text.chars().all(|character| character.is_ascii_digit()) {
        return vec![Expression::Number(text.to_owned())];
    }
    text.chars().map(Expression::Character).collect()
}
