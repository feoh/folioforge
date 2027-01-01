//! Typst math from the expression tree.

use super::typst_names::TYPST_NAMES;
use super::{Array, Class, ColumnAlignment, Expr, FractionKind, Strike, Style, tex};

/// Typst source for a TeX formula, without the dollar signs.
pub(crate) fn from_tex(source: &str) -> Result<String, String> {
    Ok(glued(tex::parse(source)?.sequence()))
}

/// Join expressions the way they read at the top level: a space separates
/// them unless an escaped character already does.
fn glued(expressions: &[Expr]) -> String {
    let mut out = String::new();
    let mut after_escape = true;
    let mut after_empty = false;
    for expression in expressions {
        let piece = render(expression);
        // An empty group or symbol leaves the spaces around it.
        let is_empty = is_empty(expression);
        if piece.is_empty() && !is_empty {
            continue;
        }
        let is_escape = piece.starts_with('\\');
        let is_prime = piece.starts_with('\'');
        if after_empty || is_empty && !out.is_empty() || !(after_escape || is_escape || is_prime) {
            out.push(' ');
        }
        after_empty = is_empty;
        after_escape = is_escape && piece.chars().count() == 2;
        out.push_str(&piece);
    }
    out
}

fn is_empty(expression: &Expr) -> bool {
    match expression {
        Expr::Group(inner) => inner.is_empty(),
        Expr::Symbol(_, text) => text.is_empty(),
        _ => false,
    }
}

fn spaced(expressions: &[Expr]) -> String {
    expressions
        .iter()
        .map(|expression| (render(expression), is_empty(expression)))
        .filter(|(piece, is_empty)| *is_empty || !piece.is_empty())
        .map(|(piece, _)| piece)
        .collect::<Vec<_>>()
        .join(" ")
}

fn contents(expression: &Expr) -> String {
    match expression {
        Expr::Group(inner) => glued(inner),
        other => render(other),
    }
}

/// A cell of a matrix. Typst would take an empty first one for no cell.
fn or_none(expression: &Expr) -> String {
    Some(contents(expression))
        .filter(|content| !content.is_empty())
        .unwrap_or_else(|| "#none".into())
}

fn script(expression: &Expr) -> String {
    let content = contents(expression);
    let is_word = !content.is_empty()
        && !matches!(expression, Expr::Group(inner) if inner.len() != 1)
        && content.chars().all(|ch| ch.is_alphanumeric() || ch == '.');
    if is_word {
        content
    } else {
        format!("({content})")
    }
}

fn render(expression: &Expr) -> String {
    match expression {
        Expr::Number(text) => text.clone(),
        Expr::Identifier(text) if text.is_empty() => "\"\"".into(),
        // A letter with a slash over it is no name that Typst knows.
        Expr::Identifier(text) if text.ends_with('\u{338}') => string(text),
        Expr::Identifier(text) => text.chars().map(word).collect(),
        Expr::Function(name) => {
            if KNOWN_OPERATORS.contains(&name.as_str()) {
                name.clone()
            } else {
                string(name)
            }
        }
        Expr::Symbol(_, text) => {
            let mut characters = text.chars();
            match (characters.next(), characters.next()) {
                (Some(ch), None) => word(ch),
                _ => match text.as_str() {
                    "⁗" => "''''".into(),
                    _ => text.chars().map(escaped).collect(),
                },
            }
        }
        Expr::Space(width) => match width {
            0 => "zws".into(),
            167 => "thin".into(),
            222 => "med".into(),
            278 => "thick".into(),
            1000 => "quad".into(),
            width if width % 1000 == 0 => format!("#h({}em)", width / 1000),
            _ => format!("#h({:.3}em)", f64::from(*width) / 1000.0),
        },
        Expr::Group(inner) if inner.is_empty() => String::new(),
        Expr::Group(inner) => glued(inner),
        Expr::Fraction(FractionKind::NoLine, above, below) => {
            format!("mat(delim: #none, {}; {})", or_none(above), or_none(below))
        }
        Expr::Fraction(_, above, below) => {
            let is_group = |part: &Expr| matches!(part, Expr::Group(_));
            if !is_group(above) && !is_group(below) {
                format!("{} / {}", render(above), render(below))
            } else {
                format!("frac({}, {})", contents(above), contents(below))
            }
        }
        Expr::Root(None, radicand) => format!("sqrt({})", contents(radicand)),
        Expr::Root(Some(index), radicand) => {
            format!("root({}, {})", contents(index), contents(radicand))
        }
        Expr::Script { base, sub, sup } => scripts(base, sub.as_deref(), sup.as_deref()),
        Expr::Stacked {
            base, under, over, ..
        } => stacked(base, under.as_deref(), over.as_deref()),
        Expr::Accent { base, mark, .. } => accent(base, mark),
        Expr::Delimited(open, content, close) => delimited(open, close, content),
        Expr::Middle(text) => {
            let symbol = match text.as_str() {
                "|" => "bar.v".into(),
                other => other.chars().map(word).collect::<String>(),
            };
            format!("mid({symbol})")
        }
        Expr::Scaled(scale, content) => {
            let percent = scale;
            format!(
                "#scale(x: {percent}%, y: {percent}%)[${}$]",
                render(content)
            )
        }
        Expr::Phantom(content) => format!("#hide[${}$]", contents(content)),
        Expr::Boxed(content) => format!(
            "#box(stroke: black, inset: 3pt, [$ {} $])",
            contents(content)
        ),
        Expr::Struck(strike, content) => {
            let option = match strike {
                Strike::Up => "",
                Strike::Down => ", inverted: #true",
                Strike::Cross => ", cross: #true",
            };
            format!("cancel({}{option})", contents(content))
        }
        Expr::Array(Array { rows, .. }) => rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| glued(cell))
                    .collect::<Vec<_>>()
                    .join(" & ")
            })
            .collect::<Vec<_>>()
            .join("\\\n"),
        Expr::Text(style, text) => styled(*style, string(text)),
        Expr::Styled(style, content) => styled(*style, glued(content)),
    }
}

fn stacked(base: &Expr, below: Option<&Expr>, above: Option<&Expr>) -> String {
    if let Expr::Accent {
        base: inner, mark, ..
    } = base
    {
        let note = match (mark.as_str(), below, above) {
            ("⏞" | "⎴", None, Some(note)) | ("⏟", Some(note), None) => Some(note),
            _ => None,
        };
        if let Some(note) = note
            && let Some(name) = accent_function(mark)
        {
            return format!("{name}({}, {})", contents(inner), contents(note));
        }
    }
    scripts(base, below, above)
}

fn scripts(base: &Expr, below: Option<&Expr>, above: Option<&Expr>) -> String {
    // Scripts need something to stand at.
    let mut out = if is_empty(base) {
        "zws".into()
    } else {
        render(base)
    };
    if let Some(Expr::Symbol(Class::Ordinary | Class::Operator, marks) | Expr::Identifier(marks)) =
        above
        && !marks.is_empty()
        && let Some(count) = prime_count(marks)
    {
        out.push_str(&"'".repeat(count));
        if let Some(below) = below {
            out.push('_');
            out.push_str(&script(below));
        }
        return out;
    }
    if let Some(below) = below {
        out.push('_');
        out.push_str(&script(below));
    }
    if let Some(above) = above {
        out.push('^');
        out.push_str(&script(above));
    }
    out
}

fn prime_count(marks: &str) -> Option<usize> {
    marks
        .chars()
        .map(|mark| match mark {
            '′' => Some(1),
            '″' => Some(2),
            '‴' => Some(3),
            '⁗' => Some(4),
            _ => None,
        })
        .sum()
}

fn accent_function(mark: &str) -> Option<&'static str> {
    Some(match mark {
        "\u{302}" => "hat",
        "\u{303}" => "tilde",
        "\u{203e}" | super::OVERBAR => "macron",
        "¯" => "overline",
        "→" => "arrow",
        "\u{20d6}" => "arrow.l",
        "\u{20e1}" => "arrow.l.r",
        "\u{307}" => "dot",
        "\u{308}" => "dot.double",
        "\u{301}" => "acute",
        "\u{300}" => "grave",
        "\u{306}" => "breve",
        "\u{30c}" => "caron",
        "\u{30a}" => "circle",
        "\u{20d0}" => "harpoon.lt",
        "\u{20d1}" | "\u{309}" => "harpoon",
        "⏞" => "overbrace",
        "⏟" => "underbrace",
        "⎴" => "overbracket",
        "_" => "underline",
        _ => return None,
    })
}

fn accent(base: &Expr, mark: &str) -> String {
    let stretches = matches!(mark, "¯" | "_" | "⏞" | "⏟" | "⎴");
    let is_group = matches!(base, Expr::Group(_));
    match mark {
        "⎵" => return format!("{}_bracket.b", script_base(base)),
        "⏜" => return format!("{}^paren.t", script_base(base)),
        "⏝" => return format!("{}_paren.b", script_base(base)),
        _ => {}
    }
    match accent_function(mark) {
        Some(name) if stretches || !is_group => format!("{name}({})", contents(base)),
        _ => {
            let mark = if mark == "→" {
                "\u{20d7}"
            } else {
                super::shown_mark(mark)
            };
            format!("accent({}, {mark})", contents(base))
        }
    }
}

fn script_base(base: &Expr) -> String {
    match base {
        Expr::Group(_) => format!("({})", contents(base)),
        _ => render(base),
    }
}

fn delimited(open: &str, close: &str, content: &[Expr]) -> String {
    if let [Expr::Fraction(FractionKind::NoLine, above, below)] = content
        && (open, close) == ("(", ")")
    {
        return format!("binom({}, {})", contents(above), contents(below));
    }
    if let [Expr::Array(Array { rows, columns, .. })] = content {
        let cells = |separator: &str, row: &[Vec<Expr>], is_matrix: bool| {
            row.iter()
                .map(|cell| match glued(cell) {
                    content if content.is_empty() && is_matrix => "#none".into(),
                    content => content,
                })
                .collect::<Vec<_>>()
                .join(separator)
        };
        // The shape of the `cases` environment, with any delimiter before it.
        let is_cases = matches!(
            columns.as_slice(),
            [ColumnAlignment::Left, ColumnAlignment::Left]
        );
        if close.is_empty() && is_cases {
            let rows: Vec<_> = rows.iter().map(|row| cells(" & ", row, false)).collect();
            return format!("cases(delim: \"{open}\", {})", rows.join(", "));
        }
        if open == "(" && close == ")" && rows.iter().all(|row| row.len() == 1) {
            let rows: Vec<_> = rows.iter().map(|row| cells(", ", row, true)).collect();
            return format!("vec({})", rows.join(", "));
        }
        let delimiter = match (open, close) {
            ("(", ")") => Some("("),
            ("[", "]") => Some("["),
            ("{", "}") => Some("{"),
            ("∣" | "∥", "∣" | "∥") => Some("||"),
            ("|", "|") => Some("|"),
            _ => None,
        };
        if let Some(delimiter) = delimiter {
            let rows: Vec<_> = rows.iter().map(|row| cells(", ", row, true)).collect();
            return format!("mat(delim: \"{delimiter}\", {})", rows.join("; "));
        }
    }
    let inner = spaced(content);
    let is_pair = matches!(
        (open, close),
        ("(", ")") | ("[", "]") | ("{", "}") | ("⟨", "⟩") | ("⌊", "⌋") | ("⌈", "⌉") | ("∥", "∥")
    );
    if is_pair {
        return format!("{open}{inner}{close}");
    }
    // Only these grow within `lr`; others are written as they are.
    let is_growing =
        |delimiter: &str| matches!(delimiter, "(" | ")" | "[" | "]" | "{" | "}" | "|" | "‖");
    if !(is_growing(open) && is_growing(close)) {
        let escaped = |delimiter: &str| {
            if delimiter.is_ascii() {
                delimiter.chars().map(word).collect()
            } else {
                delimiter.to_owned()
            }
        };
        return format!("{}{inner}{}", escaped(open), escaped(close));
    }
    let open = if open == "‖" { "bar.v.double " } else { open };
    let close = if close == "‖" {
        " bar.v.double"
    } else {
        close
    };
    format!("lr({open}{inner}{close})")
}

fn styled(style: Style, content: String) -> String {
    match style {
        Style::Normal => format!("upright({content})"),
        Style::Bold => format!("bold({content})"),
        Style::Italic => format!("italic({content})"),
        Style::BoldItalic => format!("bold(italic({content}))"),
        Style::Monospace => format!("mono({content})"),
        Style::SansSerif => format!("sans({content})"),
        Style::DoubleStruck => format!("bb({content})"),
        Style::Script => format!("cal({content})"),
        Style::Fraktur => format!("frak({content})"),
        Style::BoldScript => format!("bold(cal({content}))"),
        Style::BoldFraktur => format!("bold(frak({content}))"),
        Style::BoldSansSerif => format!("bold(sans({content}))"),
        Style::SansSerifItalic => format!("italic(sans({content}))"),
        Style::SansSerifBoldItalic => format!("bold(italic(sans({content})))"),
    }
}

pub(crate) fn string(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        if matches!(ch, '"' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

/// A symbol by its Typst name, or itself.
fn word(ch: char) -> String {
    match ch {
        '−' => "-".into(),
        '″' => "''".into(),
        '‴' => "'''".into(),
        '⁗' => "''''".into(),
        _ if ch.is_ascii() || ch == '′' => escaped(ch),
        _ => name_of(ch).map_or_else(|| ch.to_string(), str::to_owned),
    }
}

/// A character of a symbol that has more than one, which Typst must not take
/// for markup.
fn escaped(ch: char) -> String {
    match ch {
        '′' => "'".into(),
        '#' | '$' | '(' | ')' | ',' | '/' | ';' | '[' | ']' | '\\' | '^' | '_' | '|' | '"' => {
            format!("\\{ch}")
        }
        _ => ch.to_string(),
    }
}

/// Operators that Typst typesets upright on its own.
const KNOWN_OPERATORS: &[&str] = &[
    "Pr", "arccos", "arcsin", "arctan", "arg", "cos", "cosh", "cot", "coth", "csc", "ctg", "deg",
    "det", "dim", "exp", "gcd", "hom", "inf", "ker", "lg", "lim", "liminf", "limsup", "ln", "log",
    "max", "min", "mod", "sec", "sin", "sinh", "sup", "tan", "tanh", "tg",
];

fn name_of(ch: char) -> Option<&'static str> {
    TYPST_NAMES
        .binary_search_by_key(&ch, |(symbol, _)| *symbol)
        .ok()
        .map(|index| TYPST_NAMES[index].1)
}
