//! MathML output.
use super::{Array, Class, ColumnAlignment, Expr, FractionKind, Limits, Strike, Style};
use folio_core::model::MathType;

pub(super) fn document(
    expression: &Expr,
    kind: MathType,
    annotation: Option<(&str, &str)>,
) -> String {
    let writer = Writer {
        display: kind == MathType::DisplayMath,
    };
    let mut body = String::new();
    writer.single(expression, None, &mut body);
    let display = if writer.display { "block" } else { "inline" };
    let mut output =
        format!("<math display=\"{display}\" xmlns=\"http://www.w3.org/1998/Math/MathML\">");
    if let Some((encoding, source)) = annotation {
        output.push_str(&format!(
            "<semantics>{body}<annotation encoding=\"{encoding}\">{}</annotation></semantics>",
            escape(source)
        ));
    } else {
        output.push_str(&body);
    }
    output.push_str("</math>");
    output
}

pub(super) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn variant(style: Style) -> &'static str {
    match style {
        Style::Normal => "normal",
        Style::Bold => "bold",
        Style::Italic => "italic",
        Style::BoldItalic => "bold-italic",
        Style::Monospace => "monospace",
        Style::SansSerif => "sans-serif",
        Style::DoubleStruck => "double-struck",
        Style::Script => "script",
        Style::Fraktur => "fraktur",
        Style::BoldScript => "bold-script",
        Style::BoldFraktur => "bold-fraktur",
        Style::BoldSansSerif => "bold-sans-serif",
        Style::SansSerifItalic => "sans-serif-italic",
        Style::SansSerifBoldItalic => "sans-serif-bold-italic",
    }
}

/// Offset of a letter within the Latin block of a mathematical alphabet, or
/// the letters Unicode encoded elsewhere.
fn latin(style: Style, letter: char) -> Option<char> {
    let exceptions: &[(char, char)] = match style {
        Style::Italic => &[('h', 'ℎ')],
        Style::Script => &[
            ('B', 'ℬ'),
            ('E', 'ℰ'),
            ('F', 'ℱ'),
            ('H', 'ℋ'),
            ('I', 'ℐ'),
            ('L', 'ℒ'),
            ('M', 'ℳ'),
            ('R', 'ℛ'),
            ('e', 'ℯ'),
            ('g', 'ℊ'),
            ('o', 'ℴ'),
        ],
        Style::Fraktur => &[('C', 'ℭ'), ('H', 'ℌ'), ('I', 'ℑ'), ('R', 'ℜ'), ('Z', 'ℨ')],
        Style::DoubleStruck => &[
            ('C', 'ℂ'),
            ('H', 'ℍ'),
            ('N', 'ℕ'),
            ('P', 'ℙ'),
            ('Q', 'ℚ'),
            ('R', 'ℝ'),
            ('Z', 'ℤ'),
        ],
        _ => &[],
    };
    if let Some((_, mapped)) = exceptions.iter().find(|(plain, _)| *plain == letter) {
        return Some(*mapped);
    }
    let start: u32 = match style {
        Style::Normal => return None,
        Style::Bold => 0x1d400,
        Style::Italic => 0x1d434,
        Style::BoldItalic => 0x1d468,
        Style::Script => 0x1d49c,
        Style::Fraktur => 0x1d504,
        Style::DoubleStruck => 0x1d538,
        Style::SansSerif => 0x1d5a0,
        Style::BoldScript => 0x1d4d0,
        Style::BoldFraktur => 0x1d56c,
        Style::BoldSansSerif => 0x1d5d4,
        Style::SansSerifItalic => 0x1d608,
        Style::SansSerifBoldItalic => 0x1d63c,
        Style::Monospace => 0x1d670,
    };
    let offset = match letter {
        'A'..='Z' => letter as u32 - 'A' as u32,
        'a'..='z' => letter as u32 - 'a' as u32 + 26,
        _ => return None,
    };
    char::from_u32(start + offset)
}

fn greek(style: Style, letter: char) -> Option<char> {
    let start: u32 = match style {
        Style::Bold => 0x1d6a8,
        Style::Italic => 0x1d6e2,
        Style::BoldItalic => 0x1d71c,
        Style::BoldSansSerif => 0x1d756,
        Style::SansSerifBoldItalic => 0x1d790,
        _ => return None,
    };
    let offset = match letter {
        'Α'..='Ω' => letter as u32 - 'Α' as u32,
        'α'..='ω' => letter as u32 - 'α' as u32 + 26,
        '∇' => 25,
        '∂' => 51,
        'ϵ' => 52,
        'ϑ' => 53,
        'ϕ' => 55,
        'ϖ' => 57,
        _ => return None,
    };
    char::from_u32(start + offset)
}

fn digit(style: Style, digit: char) -> Option<char> {
    let start: u32 = match style {
        Style::Bold => 0x1d7ce,
        Style::DoubleStruck => 0x1d7d8,
        Style::SansSerif => 0x1d7e2,
        Style::BoldSansSerif => 0x1d7ec,
        Style::Monospace => 0x1d7f6,
        _ => return None,
    };
    char::from_u32(start + digit.to_digit(10)?)
}

/// Letters of a mathematical alphabet; characters it lacks stay as they are.
pub(super) fn restyle(style: Style, text: &str) -> String {
    text.chars()
        .map(|character| {
            latin(style, character)
                .or_else(|| greek(style, character))
                .or_else(|| digit(style, character))
                .unwrap_or(character)
        })
        .collect()
}

fn is_upright_greek(text: &str) -> bool {
    let mut characters = text.chars();
    matches!(
        (characters.next(), characters.next()),
        (Some('Α'..='Ω'), None)
    )
}

fn width(thousandths: i32) -> String {
    let sign = if thousandths < 0 { "-" } else { "" };
    let magnitude = thousandths.unsigned_abs();
    let digits = format!("{:03}", magnitude % 1000);
    let fraction = digits.trim_end_matches('0');
    let fraction = if fraction.is_empty() { "0" } else { fraction };
    format!("{sign}{}.{fraction}em", magnitude / 1000)
}

const APPLY_FUNCTION: &str = "<mo>\u{2061}</mo>";

struct Writer {
    display: bool,
}

impl Writer {
    fn row(&self, sequence: &[Expr], style: Option<Style>, out: &mut String) {
        out.push_str("<mrow>");
        self.children(sequence, style, out);
        out.push_str("</mrow>");
    }

    fn children(&self, sequence: &[Expr], style: Option<Style>, out: &mut String) {
        // A function at the end is applied to nothing.
        if let [before @ .., last] = sequence {
            for child in before {
                self.in_row(child, style, out);
            }
            self.single(last, style, out);
        }
    }

    /// An expression with neighbors: functions are marked as applied.
    fn in_row(&self, expression: &Expr, style: Option<Style>, out: &mut String) {
        if let Expr::Function(_) = expression {
            out.push_str("<mrow>");
            self.single(expression, style, out);
            match style {
                Some(style) => out.push_str(&format!(
                    "<mo mathvariant=\"{}\">\u{2061}</mo>",
                    variant(style)
                )),
                None => out.push_str(APPLY_FUNCTION),
            }
            out.push_str("</mrow>");
        } else {
            self.single(expression, style, out);
        }
    }

    /// `mi`, whose Latin letters are italic unless a style says otherwise.
    fn identifier(&self, text: &str, style: Option<Style>, attributes: &str, out: &mut String) {
        let upright = is_upright_greek(text);
        let (style, text) = match style {
            None if upright => (Some(Style::Normal), text.to_owned()),
            None => (None, text.to_owned()),
            Some(Style::Bold) if !upright => {
                (Some(Style::BoldItalic), restyle(Style::BoldItalic, text))
            }
            Some(style) => (Some(style), restyle(style, text)),
        };
        let style = style
            .map(|style| format!(" mathvariant=\"{}\"", variant(style)))
            .unwrap_or_default();
        out.push_str(&format!("<mi{style}{attributes}>{}</mi>", escape(&text)));
    }

    fn token(&self, tag: &str, text: &str, style: Option<Style>, out: &mut String) {
        let (attribute, text) = match style {
            Some(style) => (
                format!(" mathvariant=\"{}\"", variant(style)),
                restyle(style, text),
            ),
            None => (String::new(), text.to_owned()),
        };
        out.push_str(&format!("<{tag}{attribute}>{}</{tag}>", escape(&text)));
    }

    fn symbol(
        &self,
        class: Class,
        text: &str,
        percent: Option<u16>,
        style: Option<Style>,
        out: &mut String,
    ) {
        let size = percent
            .map(|percent| format!(" minsize=\"{percent}%\" maxsize=\"{percent}%\""))
            .unwrap_or_default();
        let stretch = if percent.is_some() { "true" } else { "false" };
        let form = match class {
            Class::Ordinary => {
                let attributes = if percent.is_some() {
                    format!("{size} stretchy=\"true\"")
                } else {
                    String::new()
                };
                self.identifier(text, style, &attributes, out);
                return;
            }
            Class::Open => format!(" stretchy=\"{stretch}\" form=\"prefix\""),
            Class::Close => format!(" stretchy=\"{stretch}\" form=\"postfix\""),
            _ if percent.is_some() => " stretchy=\"true\"".to_owned(),
            _ => String::new(),
        };
        let text = style.map_or_else(|| text.to_owned(), |style| restyle(style, text));
        let style = style
            .map(|style| format!(" mathvariant=\"{}\"", variant(style)))
            .unwrap_or_default();
        out.push_str(&format!("<mo{size}{form}{style}>{}</mo>", escape(&text)));
    }

    fn single(&self, expression: &Expr, style: Option<Style>, out: &mut String) {
        match expression {
            Expr::Number(text) => self.token("mn", text, style, out),
            Expr::Identifier(text) => self.identifier(text, style, "", out),
            Expr::Function(text) => match style {
                Some(style) => self.identifier(text, Some(style), "", out),
                None => self.token("mi", text, Some(Style::Normal), out),
            },
            Expr::Symbol(class, text) => self.symbol(*class, text, None, style, out),
            Expr::Scaled(percent, inner) => match inner.as_ref() {
                Expr::Symbol(class, text) => self.symbol(*class, text, Some(*percent), style, out),
                other => self.single(other, style, out),
            },
            Expr::Space(thousandths) => out.push_str(&format!(
                "<mspace width=\"{}\"></mspace>",
                width(*thousandths)
            )),
            // A quantity without a unit is a group too.
            Expr::Group(children) if children.len() == 1 => self.children(children, style, out),
            Expr::Group(children) => self.row(children, style, out),
            Expr::Delimited(open, content, close) => {
                let style_attribute = style.map_or_else(String::new, |style| {
                    format!(" mathvariant=\"{}\"", variant(style))
                });
                let fence = |text: &str, form: &str, out: &mut String| {
                    if !text.is_empty() {
                        out.push_str(&format!(
                            "<mo stretchy=\"true\" form=\"{form}\"{style_attribute}>{}</mo>",
                            escape(text)
                        ));
                    }
                };
                out.push_str("<mrow>");
                fence(open, "prefix", out);
                self.children(content, style, out);
                fence(close, "postfix", out);
                out.push_str("</mrow>");
            }
            Expr::Middle(text) => out.push_str(&format!(
                "<mo stretchy=\"true\" form=\"infix\">{}</mo>",
                escape(text)
            )),
            Expr::Script { base, sub, sup } => {
                self.scripts(["msub", "msup", "msubsup"], base, sub, sup, style, out);
            }
            Expr::Stacked {
                limits,
                base,
                under,
                over,
            } => {
                if *limits == Limits::Movable && !self.display {
                    self.scripts(["msub", "msup", "msubsup"], base, under, over, style, out);
                } else {
                    self.scripts(
                        ["munder", "mover", "munderover"],
                        base,
                        under,
                        over,
                        style,
                        out,
                    );
                }
            }
            Expr::Accent { above, mark, base } => {
                let tag = if *above { "mover" } else { "munder" };
                out.push_str(&format!("<{tag}>"));
                self.single(base, style, out);
                out.push_str(&format!(
                    "<mo accent=\"true\">{}</mo></{tag}>",
                    escape(super::shown_mark(mark))
                ));
            }
            Expr::Fraction(kind, numerator, denominator) => {
                let (before, attribute, after) = match kind {
                    FractionKind::Normal => ("", "", ""),
                    FractionKind::NoLine => ("", " linethickness=\"0\"", ""),
                    FractionKind::Display => ("<mstyle displaystyle=\"true\">", "", "</mstyle>"),
                    FractionKind::Text => ("<mstyle displaystyle=\"false\">", "", "</mstyle>"),
                };
                out.push_str(&format!("{before}<mfrac{attribute}>"));
                self.single(numerator, style, out);
                self.single(denominator, style, out);
                out.push_str(&format!("</mfrac>{after}"));
            }
            Expr::Root(None, radicand) => self.wrap("msqrt", "", &[radicand], style, out),
            Expr::Root(Some(index), radicand) => {
                self.wrap("mroot", "", &[radicand, index], style, out);
            }
            Expr::Array(array) => self.array(array, style, out),
            Expr::Text(text_style, text) => {
                // Renderers trim outer spaces of text, so they are repeated as
                // math space.
                const WORD_SPACE: &str = "<mspace width=\"0.333em\"></mspace>";
                let leading = text.starts_with(' ');
                let trailing = text.ends_with(' ');
                if leading || trailing {
                    out.push_str("<mrow>");
                }
                if leading {
                    out.push_str(WORD_SPACE);
                }
                self.token("mtext", text, Some(style.unwrap_or(*text_style)), out);
                if trailing {
                    out.push_str(WORD_SPACE);
                }
                if leading || trailing {
                    out.push_str("</mrow>");
                }
            }
            Expr::Styled(inner, children) => {
                if let [only] = children.as_slice() {
                    self.single(only, Some(*inner), out);
                } else {
                    self.row(children, Some(*inner), out);
                }
            }
            Expr::Boxed(inner) => {
                self.wrap("menclose", " notation=\"box\"", &[inner], style, out);
            }
            Expr::Phantom(inner) => self.wrap("mphantom", "", &[inner], style, out),
            Expr::Struck(strike, inner) => {
                let notation = match strike {
                    Strike::Up => " notation=\"updiagonalstrike\"",
                    Strike::Down => " notation=\"downdiagonalstrike\"",
                    Strike::Cross => " notation=\"updiagonalstrike downdiagonalstrike\"",
                };
                self.wrap("menclose", notation, &[inner], style, out);
            }
        }
    }

    fn wrap(
        &self,
        tag: &str,
        attributes: &str,
        children: &[&Expr],
        style: Option<Style>,
        out: &mut String,
    ) {
        out.push_str(&format!("<{tag}{attributes}>"));
        for child in children {
            self.single(child, style, out);
        }
        out.push_str(&format!("</{tag}>"));
    }

    fn scripts(
        &self,
        [with_first, with_second, with_both]: [&str; 3],
        base: &Expr,
        first: &Option<Box<Expr>>,
        second: &Option<Box<Expr>>,
        style: Option<Style>,
        out: &mut String,
    ) {
        let tag = match (first, second) {
            (Some(_), Some(_)) => with_both,
            (Some(_), None) => with_first,
            _ => with_second,
        };
        out.push_str(&format!("<{tag}>"));
        if tag.starts_with("ms") {
            self.in_row(base, style, out);
        } else {
            self.single(base, style, out);
        }
        for script in [first, second].into_iter().flatten() {
            // An exclamation mark or other symbol placed over a base must not
            // be taken for an accent.
            match script.as_ref() {
                Expr::Symbol(_, text) if tag.starts_with("mo") || tag.starts_with("mu") => {
                    let accent = super::classes::is_spanning(text);
                    out.push_str(&format!("<mo accent=\"{accent}\">{}</mo>", escape(text)))
                }
                script => self.single(script, style, out),
            }
        }
        out.push_str(&format!("</{tag}>"));
    }

    fn array(&self, array: &Array, style: Option<Style>, out: &mut String) {
        out.push_str("<mtable>");
        for row in &array.rows {
            out.push_str("<mtr>");
            for (index, cell) in row.iter().enumerate() {
                let (name, padding) = match array.columns.get(index) {
                    Some(ColumnAlignment::Left) => ("left", "; padding-left: 0"),
                    Some(ColumnAlignment::Right) => ("right", "; padding-right: 0"),
                    _ => ("center", ""),
                };
                let padding = if array.aligned { padding } else { "" };
                out.push_str(&format!(
                    "<mtd columnalign=\"{name}\" style=\"text-align: {name}{padding}\">"
                ));
                self.children(cell, style, out);
                out.push_str("</mtd>");
            }
            out.push_str("</mtr>");
        }
        out.push_str("</mtable>");
    }
}
