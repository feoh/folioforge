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

/// Braces around anything of more than one word, and around a group that
/// stands for its class.
fn braced(expression: &Expr, display: bool) -> String {
    let (content, is_single_group) = match expression {
        Expr::Group(inner) => (sequence(inner, display), inner.len() == 1),
        // An alphabet that eqn lacks leaves only the braces of its content.
        Expr::Styled(..) => {
            let content = render(expression, display);
            let is_only_braces = content.starts_with('{') && content.contains(' ');
            return if content == "{}" {
                "{\"\"}".into()
            } else if is_only_braces {
                format!("{{{content}}}")
            } else {
                braced_text(content, false)
            };
        }
        other => (render(other, display), false),
    };
    if content.is_empty() {
        return if matches!(expression, Expr::Identifier(_)) {
            String::new()
        } else {
            "{\"\"}".into()
        };
    }
    braced_text(content, is_single_group)
}

fn braced_text(content: String, is_single_group: bool) -> String {
    let is_word = !is_single_group && !content.contains(' ');
    if content == "\"\"" || !is_word && !is_wrapped(&content) {
        format!("{{{content}}}")
    } else {
        content
    }
}

fn is_wrapped(content: &str) -> bool {
    if !content.starts_with('{') {
        return false;
    }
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
        Expr::Identifier(text) if text.ends_with('\u{338}') => characters(text),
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
        Expr::Symbol(class, text)
            if matches!(
                class,
                Class::Ordinary | Class::Open | Class::Close | Class::Punctuation
            ) && is_bare_word(text) =>
        {
            text.clone()
        }
        Expr::Symbol(class, text) if text.chars().count() > 1 => {
            let space = if class.is_spaced() { " " } else { "" };
            format!("roman{{\"{space}{} \"}}", characters(text))
        }
        Expr::Symbol(_, text) => match text.as_str() {
            "′" => "prime".into(),
            _ => text.chars().map(symbol).collect(),
        },
        Expr::Space(width) => match width {
            // Up to three and up to five eighteenths of an em.
            1..=221 => "^".into(),
            222..=332 => "~".into(),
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
            // After a subscript, `'` would become a part of it.
            if sub.is_none()
                && let Some(marks) = primes(sup.as_deref())
            {
                return format!("{}{marks}", braced(base, display));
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
        } if !display => match primes(over.as_deref()) {
            Some(marks) if under.is_none() => format!("{}{marks}", braced(base, display)),
            _ => attached(
                display,
                base,
                (" sub ", under.as_deref()),
                (" sup ", over.as_deref()),
            ),
        },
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
                _ => super::shown_mark(mark)
                    .chars()
                    .map(symbol)
                    .collect::<String>(),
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

/// The apostrophes for a superscript that is a prime mark.
fn primes(sup: Option<&Expr>) -> Option<String> {
    let Some(Expr::Symbol(Class::Ordinary | Class::Operator, mark)) = sup else {
        return None;
    };
    let count = "′″‴⁗".chars().position(|prime| mark.starts_with(prime))?;
    Some("'".repeat(count + 1))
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
                Some([Expr::Group(inner)]) if let [single] = inner.as_slice() => {
                    braced(single, display)
                }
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

/// Whether eqn shows a text without quotes as it is. Pandoc leaves the quotes
/// of other texts away, too, but then eqn drops the spaces, and takes `over`,
/// `"`, `@` and the like for its own.
fn is_bare_word(text: &str) -> bool {
    // At the start of a line, a dot makes a request of it.
    !text.starts_with('.')
        && text.chars().any(|ch| ch.is_ascii_alphanumeric())
        && text.chars().all(|ch| {
            ch.is_ascii_graphic() && !matches!(ch, '{' | '}' | '"' | '~' | '^' | '\\' | '@' | '\'')
        })
        && !EQN_WORDS.contains(&text.to_ascii_lowercase().as_str())
}

/// The words, in lower case, that eqn replaces or obeys.
const EQN_WORDS: &[&str] = &[
    "above",
    "accent",
    "alpha",
    "approx",
    "back",
    "bar",
    "beta",
    "big",
    "bold",
    "ccol",
    "cdot",
    "cdots",
    "chartype",
    "chi",
    "col",
    "copy",
    "cpile",
    "define",
    "del",
    "delim",
    "delta",
    "dot",
    "dotdot",
    "down",
    "dyad",
    "epsilon",
    "eta",
    "fat",
    "font",
    "from",
    "fwd",
    "gamma",
    "gbfont",
    "gfont",
    "gifont",
    "grad",
    "grfont",
    "gsize",
    "half",
    "hat",
    "ifdef",
    "include",
    "inf",
    "int",
    "inter",
    "iota",
    "italic",
    "kappa",
    "lambda",
    "lcol",
    "ldots",
    "left",
    "lineup",
    "lpile",
    "mark",
    "matrix",
    "mu",
    "ndefine",
    "nosplit",
    "nothing",
    "nu",
    "omega",
    "omicron",
    "opprime",
    "over",
    "partial",
    "phi",
    "pi",
    "pile",
    "prime",
    "prod",
    "psi",
    "rcol",
    "reset",
    "rho",
    "right",
    "roman",
    "rpile",
    "sdefine",
    "set",
    "sigma",
    "size",
    "smallover",
    "space",
    "special",
    "split",
    "sqrt",
    "sub",
    "sum",
    "sup",
    "tau",
    "tdefine",
    "theta",
    "tilde",
    "times",
    "to",
    "type",
    "uaccent",
    "undef",
    "under",
    "union",
    "up",
    "upsilon",
    "utilde",
    "vcenter",
    "vec",
    "xi",
    "zeta",
];

fn quoted(text: &str) -> String {
    let text = text.replace('\\', "\\[rs]").replace('"', "\\\"");
    format!("\"{text}\"")
}

/// The characters of a symbol that has more than one. A slash over a character
/// makes one glyph of both.
fn characters(text: &str) -> String {
    let code = |ch: char| format!("u{:04X}", u32::from(ch));
    if text.ends_with('\u{338}') {
        let codes: Vec<_> = text.chars().map(code).collect();
        return format!("\\[{}]", codes.join(" "));
    }
    text.chars()
        .map(|ch| match ch {
            '\\' => "\\[rs]".into(),
            '"' => "\\\"".into(),
            _ if ch.is_ascii() => ch.to_string(),
            _ => format!("\\[{}]", code(ch)),
        })
        .collect()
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
        // The fonts of groff have no glyph for the character itself.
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

#[cfg(test)]
mod tests {
    use super::tex_to_eqn;

    #[test]
    fn small_spaces_are_thin_or_medium() {
        let eqn = |source: &str| tex_to_eqn(source, false).unwrap();
        for (width, expected) in [(1, "^"), (3, "^"), (4, "~"), (5, "~"), (6, "fwd 33")] {
            assert_eq!(eqn(&format!("\\mspace{{{width}mu}}")), expected);
        }
        assert_eq!(eqn("\\hspace{0.22em}"), "^");
        assert_eq!(eqn("\\hspace{0.33em}"), "~");
    }

    #[test]
    fn a_prime_stays_out_of_the_subscript() {
        assert_eq!(tex_to_eqn("\\sum'", false).unwrap(), "sum'");
        assert_eq!(tex_to_eqn("\\sum'", true).unwrap(), "sum to prime");
        assert_eq!(tex_to_eqn("x_1'", false).unwrap(), "x sub 1 sup prime");
    }

    #[test]
    fn a_classed_number_keeps_its_braces() {
        for (source, expected) in [
            ("{1}^2", "1 sup 2"),
            ("\\mathrel{1}^2", "{1} sup 2"),
            ("\\frac{\\mathrel{1}}{\\mathbin{12}}", "{1} over {12}"),
            ("\\mathrel{x^2}^2", "{x sup 2} sup 2"),
            (
                "\\begin{matrix}\\mathrel{12}\\end{matrix}",
                "matrix{\nccol{ 12 }\n}",
            ),
        ] {
            assert_eq!(tex_to_eqn(source, false).unwrap(), expected, "{source}");
        }
    }

    #[test]
    fn only_words_that_eqn_leaves_alone_lose_their_quotes() {
        for (text, expected) in [
            ("xy", "xy"),
            ("x(y)", "x(y)"),
            ("1 2", "roman{\"1 2 \"}"),
            ("over", "roman{\"over \"}"),
            ("Alpha", "roman{\"Alpha \"}"),
            ("x@y", "roman{\"x@y \"}"),
            (".sp", "roman{\".sp \"}"),
        ] {
            let source = format!("\\mathopen{{\\text{{{text}}}}}");
            assert_eq!(tex_to_eqn(&source, false).unwrap(), expected, "{text}");
        }
    }
}
