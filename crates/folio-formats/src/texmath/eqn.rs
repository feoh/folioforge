//! `eqn` source for roff output.

use super::{Array, Class, ColumnAlignment, Expr, FractionKind, Limits, Style, tex};

pub(crate) fn tex_to_eqn(source: &str, display: bool) -> Result<String, String> {
    Ok(sequence(tex::parse(source)?.sequence(), display))
}

fn sequence(expressions: &[Expr], display: bool) -> String {
    expressions
        .iter()
        .map(|expression| render(expression, display))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Braces around anything of more than one word.
fn braced(expression: &Expr, display: bool) -> String {
    let content = match expression {
        Expr::Group(inner) => sequence(inner, display),
        other => render(other, display),
    };
    if content.is_empty() {
        return if matches!(expression, Expr::Identifier(_)) {
            String::new()
        } else {
            "{\"\"}".into()
        };
    }
    if content == "\"\"" || content.contains(' ') && !is_wrapped(&content) {
        format!("{{{content}}}")
    } else {
        content
    }
}

fn is_wrapped(content: &str) -> bool {
    let mut depth = 0;
    for (index, ch) in content.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return index + 1 == content.len();
        }
    }
    false
}

fn render(expression: &Expr, display: bool) -> String {
    match expression {
        Expr::Number(text) => text.clone(),
        Expr::Identifier(text) => text.chars().map(symbol).collect(),
        Expr::Function(name) => {
            const KNOWN: &[&str] = &[
                "sin", "cos", "tan", "arc", "sinh", "cosh", "tanh", "log", "ln", "exp", "min",
                "max", "lim",
            ];
            if KNOWN.contains(&name.as_str()) {
                name.clone()
            } else {
                quoted(name)
            }
        }
        Expr::Symbol(_, text) if text == ":=" => "roman{\" := \"}".into(),
        Expr::Symbol(_, text) => match text.as_str() {
            "′" => "prime".into(),
            _ => text.chars().map(symbol).collect(),
        },
        Expr::Space(width) => match width {
            111 | 167 => "^".into(),
            222 | 278 => "~".into(),
            0.. => format!("fwd {}", width / 10),
            _ => format!("back {}", -width / 10),
        },
        Expr::Group(inner) if inner.is_empty() => "{\"\"}".into(),
        Expr::Group(inner) => format!("{{{}}}", sequence(inner, display)),
        Expr::Fraction(FractionKind::NoLine, above, below) => {
            format!("{} / {}", braced(above, display), braced(below, display))
        }
        Expr::Fraction(_, above, below) => {
            format!("{} over {}", braced(above, display), braced(below, display))
        }
        Expr::Root(None, radicand) => format!("sqrt {}", braced(radicand, display)),
        Expr::Root(Some(index), radicand) => {
            format!(
                "\"\" sup {} sqrt {}",
                braced(index, display),
                braced(radicand, display)
            )
        }
        Expr::Script { base, sub, sup } => {
            if sub.is_none()
                && let Some(Expr::Symbol(Class::Ordinary | Class::Operator, mark)) = sup.as_deref()
                && let Some(count) = "′″‴⁗".chars().position(|prime| mark.starts_with(prime))
            {
                return format!("{}{}", braced(base, display), "'".repeat(count + 1));
            }
            attached(
                display,
                base,
                (" sub ", sub.as_deref()),
                (" sup ", sup.as_deref()),
            )
        }
        Expr::Stacked {
            limits: Limits::Movable,
            base,
            under,
            over,
        } if !display => attached(
            display,
            base,
            (" sub ", under.as_deref()),
            (" sup ", over.as_deref()),
        ),
        Expr::Stacked {
            base, under, over, ..
        } => attached(
            display,
            base,
            (" from ", under.as_deref()),
            (" to ", over.as_deref()),
        ),
        Expr::Accent { base, mark, above } => {
            let mark = match mark.as_str() {
                "_" => "_".into(),
                "→" => "\\[u20D7]".into(),
                _ => mark.chars().map(symbol).collect::<String>(),
            };
            let side = if *above { "to" } else { "from" };
            format!("{} {side} {mark}", braced(base, display))
        }
        Expr::Delimited(open, content, close) => {
            let delimiter = |text: &str| {
                if text.is_empty() {
                    "\"\"".to_owned()
                } else {
                    text.to_owned()
                }
            };
            format!(
                "left {} {} right {}",
                delimiter(open),
                sequence(content, display),
                delimiter(close)
            )
        }
        Expr::Middle(text) => quoted(text),
        Expr::Scaled(_, content) | Expr::Boxed(content) | Expr::Struck(_, content) => {
            render(content, display)
        }
        Expr::Phantom(content) => format!("hphantom {}", braced(content, display)),
        Expr::Array(content) => array(content, display),
        Expr::Text(style, text) => {
            let prefix = match style {
                Style::Normal => "roman ",
                Style::Bold => "bold ",
                Style::BoldItalic => "bold italic ",
                _ => "",
            };
            format!("{prefix}{}", quoted(text))
        }
        Expr::Styled(style, content) => {
            let prefix = match style {
                Style::Normal => "roman ",
                Style::Bold => "bold ",
                Style::Italic => "italic ",
                Style::BoldItalic => "bold italic ",
                _ => "",
            };
            format!("{prefix}{{{}}}", sequence(content, display))
        }
    }
}

fn array(content: &Array, display: bool) -> String {
    let rows = &content.rows;
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = String::from("matrix{\n");
    for index in 0..width {
        let align = content
            .columns
            .get(index)
            .unwrap_or(&ColumnAlignment::Center);
        let cells: Vec<String> = rows
            .iter()
            .map(|row| match row.get(index).map(Vec::as_slice) {
                Some([]) => "{\"\"}".into(),
                Some([single]) => braced(single, display),
                Some(cell) => format!("{{{}}}", sequence(cell, display)),
                None => String::new(),
            })
            .filter(|cell| !cell.is_empty())
            .collect();
        let name = match align {
            ColumnAlignment::Left => "lcol",
            ColumnAlignment::Center => "ccol",
            ColumnAlignment::Right => "rcol",
        };
        out.push_str(&format!("{name}{{ {} }}\n", cells.join(" above ")));
    }
    out.push('}');
    out
}

fn quoted(text: &str) -> String {
    let text = text.replace('\\', "\\[rs]").replace('"', "\\\"");
    format!("\"{text}\"")
}

fn symbol(ch: char) -> String {
    let name = match ch {
        '−' => "-",
        '{' => "\\[lC]",
        '}' => "\\[rC]",
        '→' => "->",
        '←' => "<-",
        '≤' => "<=",
        '≥' => ">=",
        '≠' => "!=",
        '≡' => "==",
        '±' => "+-",
        '×' => "times",
        '∞' => "inf",
        '∂' => "partial",
        '½' => "half",
        '′' => "prime",
        '≈' => "approx",
        '∇' => "grad",
        '…' => "...",
        '⋯' => "cdots",
        '∑' => "sum",
        '∫' => "int",
        '∏' => "prod",
        '⋃' => "inter",
        '⋂' => "union",
        '·' => "cdot",
        '≪' => "<<",
        '≫' => ">>",
        'α' => "alpha",
        'β' => "beta",
        'γ' => "gamma",
        'δ' => "delta",
        'ϵ' => "epsilon",
        'ζ' => "zeta",
        'η' => "eta",
        'θ' => "theta",
        'ι' => "iota",
        'κ' => "kappa",
        'λ' => "lambda",
        'μ' => "mu",
        'ν' => "nu",
        'ξ' => "xi",
        'ο' => "omicron",
        'π' => "pi",
        'ρ' => "rho",
        'σ' => "sigma",
        'τ' => "tau",
        'υ' => "upsilon",
        'ϕ' => "phi",
        'φ' => "varphi",
        'χ' => "chi",
        'ψ' => "psi",
        'ω' => "omega",
        'Γ' => "GAMMA",
        'Δ' => "DELTA",
        'Θ' => "THETA",
        'Λ' => "LAMBDA",
        'Ξ' => "XI",
        'Π' => "PI",
        'Σ' => "SIGMA",
        'Υ' => "UPSILON",
        'Φ' => "PHI",
        'Ψ' => "PSI",
        'Ω' => "OMEGA",
        _ if ch.is_ascii() => return ch.to_string(),
        _ => return format!("\\[u{:04X}]", u32::from(ch)),
    };
    name.to_owned()
}

fn attached(
    display: bool,
    base: &Expr,
    low: (&str, Option<&Expr>),
    high: (&str, Option<&Expr>),
) -> String {
    let mut out = braced(base, display);
    for (word, script) in [low, high] {
        if let Some(script) = script {
            out.push_str(word);
            out.push_str(&braced(script, display));
        }
    }
    out
}
