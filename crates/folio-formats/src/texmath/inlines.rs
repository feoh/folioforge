//! Linear rendering of math as document inlines.
use super::{Class, Expr, Limits, Style, mathml::restyle};
use folio_core::model::{Attr, Inline};

const RELATION_SPACE: &str = "\u{2004}";
const BINARY_SPACE: &str = "\u{2005}";
const THIN_SPACE: &str = "\u{2006}";

type Rendered = Result<Vec<Inline>, String>;

pub(super) fn render(expression: &Expr) -> Rendered {
    let mut out = Vec::new();
    sequence(expression.sequence(), None, &mut out)?;
    Ok(out)
}

/// Math that needs two-dimensional layout is not wrong, so no reason is given.
fn unsupported() -> String {
    String::new()
}

/// Symbols and spaces stay separate strings, which ICML output shows.
fn push_text(out: &mut Vec<Inline>, text: &str) {
    out.push(Inline::Str(text.to_owned()));
}

/// Text in a math style: alphabets become letters, the rest become markup.
fn styled(style: Style, text: &str) -> Inline {
    let string = |text: &str| Inline::Str(text.to_owned());
    match style {
        Style::Normal | Style::SansSerif => string(text),
        Style::Bold | Style::BoldSansSerif => Inline::Strong(vec![string(text)]),
        Style::Italic | Style::SansSerifItalic => Inline::Emph(vec![string(text)]),
        Style::BoldItalic | Style::SansSerifBoldItalic => {
            Inline::Strong(vec![Inline::Emph(vec![string(text)])])
        }
        Style::Monospace => Inline::Code(Attr::empty(), text.to_owned()),
        Style::DoubleStruck | Style::Script | Style::Fraktur => string(&restyle(style, text)),
        Style::BoldScript | Style::BoldFraktur => {
            Inline::Strong(vec![string(&restyle(style, text))])
        }
    }
}

/// Adds styled text. Empty text leaves nothing behind, not even its style.
fn push_styled(out: &mut Vec<Inline>, style: Style, text: &str) {
    if !text.is_empty() {
        out.push(styled(style, text));
    }
}

fn symbol(text: &str, style: Option<Style>, out: &mut Vec<Inline>) {
    push_styled(out, style.unwrap_or(Style::Normal), text);
}

fn sequence(
    expressions: &[Expr],
    style: Option<Style>,
    out: &mut Vec<Inline>,
) -> Result<(), String> {
    let mut index = 0;
    while let Some(expression) = expressions.get(index) {
        index += 1;
        let next = expressions.get(index);
        let Expr::Symbol(class, text) = expression else {
            single(expression, style, out)?;
            continue;
        };
        let (before, after) = match (class, next) {
            (_, Some(Expr::Space(_))) => ("", ""),
            (Class::Binary, Some(_)) => (BINARY_SPACE, BINARY_SPACE),
            (
                Class::Relation | Class::Punctuation,
                Some(Expr::Symbol(Class::Punctuation, following)),
            ) => {
                symbol(text, style, out);
                symbol(following, style, out);
                index += 1;
                continue;
            }
            (Class::Relation, Some(_)) => (RELATION_SPACE, RELATION_SPACE),
            (Class::Punctuation, Some(Expr::Symbol(Class::Close, _)))
                if index >= 2 && matches!(expressions[index - 2], Expr::Symbol(Class::Open, _)) =>
            {
                ("", "")
            }
            (Class::Punctuation, Some(_)) => ("", THIN_SPACE),
            _ => ("", ""),
        };
        if !before.is_empty() {
            push_text(out, before);
        }
        symbol(text, style, out);
        if !after.is_empty() {
            push_text(out, after);
        }
    }
    Ok(())
}

/// The characters for a space. A wide one is made of narrower ones, with the
/// whole ems last.
fn space(thousandths: i32) -> String {
    let narrow = match thousandths % 1000 {
        _ if thousandths <= -1000 => return "\u{200b}".to_owned(),
        ..=111 => "\u{200a}".to_owned(),
        112..=167 => THIN_SPACE.to_owned(),
        168..=222 => "\u{a0}".to_owned(),
        223..=278 => BINARY_SPACE.to_owned(),
        279..=389 => RELATION_SPACE.to_owned(),
        390..=500 => "\u{2000}".to_owned(),
        rest => format!("\u{2000}{}", space(rest - 500)),
    };
    let ems = usize::try_from(thousandths / 1000).unwrap_or(0);
    narrow + &"\u{2001}".repeat(ems)
}

fn combining_mark(mark: &str) -> Option<&str> {
    Some(match mark {
        "\u{203e}" => "\u{304}",
        "→" => "\u{20d7}",
        "\u{301}" | "\u{300}" | "\u{306}" | "\u{30c}" | "\u{307}" | "\u{30a}" | "\u{20d6}"
        | "\u{302}" | "\u{303}" => mark,
        _ => return None,
    })
}

fn single(expression: &Expr, style: Option<Style>, out: &mut Vec<Inline>) -> Result<(), String> {
    match expression {
        Expr::Number(text) => symbol(text, style, out),
        Expr::Identifier(text) if text.is_empty() => {}
        Expr::Identifier(text) => out_identifier(text, style, out),
        Expr::Function(text) => {
            symbol(text, style, out);
            push_text(out, THIN_SPACE);
        }
        Expr::Symbol(_, text) | Expr::Middle(text) => symbol(text, style, out),
        Expr::Space(thousandths) => push_text(out, &space(*thousandths)),
        Expr::Group(children) => sequence(children, style, out)?,
        Expr::Delimited(open, content, close) => {
            if !open.is_empty() {
                symbol(open, style, out);
            }
            if let [only] = content.as_slice() {
                single(only, style, out)?;
            } else {
                sequence(content, style, out)?;
            }
            if !close.is_empty() {
                symbol(close, style, out);
            }
        }
        Expr::Script { base, sub, sup } => scripts(base, sub, sup, style, out)?,
        Expr::Stacked {
            limits: Limits::Movable,
            base,
            under,
            over,
        } if under.is_none() || over.is_none() => scripts(base, under, over, style, out)?,
        Expr::Accent {
            above: true,
            mark,
            base,
        } => match (base.as_ref(), combining_mark(mark)) {
            (Expr::Identifier(text), Some(mark)) => {
                out_identifier(&format!("{text}{mark}"), style, out);
            }
            _ => return Err(unsupported()),
        },
        Expr::Scaled(_, inner) => single(inner, style, out)?,
        Expr::Text(text_style, text) => push_styled(out, *text_style, text),
        Expr::Styled(inner, children) => sequence(children, Some(*inner), out)?,
        Expr::Accent { .. }
        | Expr::Stacked { .. }
        | Expr::Fraction(..)
        | Expr::Root(..)
        | Expr::Array(_)
        | Expr::Boxed(_)
        | Expr::Phantom(_)
        | Expr::Struck(..) => return Err(unsupported()),
    }
    Ok(())
}

fn out_identifier(text: &str, style: Option<Style>, out: &mut Vec<Inline>) {
    // Primes that stand for themselves are no letters.
    if style.is_none() && matches!(text, "′" | "″" | "‴" | "⁗") {
        push_text(out, text);
        return;
    }
    out.push(styled(style.unwrap_or(Style::Italic), text));
}

fn scripts(
    base: &Expr,
    sub: &Option<Box<Expr>>,
    sup: &Option<Box<Expr>>,
    style: Option<Style>,
    out: &mut Vec<Inline>,
) -> Result<(), String> {
    bare(base, style, out)?;
    if let Some(sub) = sub {
        let mut content = Vec::new();
        bare(sub, style, &mut content)?;
        out.push(Inline::Subscript(content));
    }
    if let Some(sup) = sup {
        let mut content = Vec::new();
        bare(sup, style, &mut content)?;
        out.push(Inline::Superscript(content));
    }
    Ok(())
}

/// A base or script: a function here is not applied to anything.
fn bare(expression: &Expr, style: Option<Style>, out: &mut Vec<Inline>) -> Result<(), String> {
    if let Expr::Function(text) = expression {
        symbol(text, style, out);
        Ok(())
    } else {
        single(expression, style, out)
    }
}
