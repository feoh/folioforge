//! Writing expressions as TeX with the spacing Pandoc uses.
use super::{Expression, TextStyle, characters::CHARACTERS, group};

/// What a character does to the text around it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Class {
    Ordinary,
    /// Set off by spaces: relations and binary operators.
    Relation,
    /// Takes limits, such as a sum.
    Operator,
    /// A delimiter, accent or root.
    Fence,
    Space,
}

fn look_up(character: char) -> Option<(&'static str, Class)> {
    CHARACTERS
        .binary_search_by_key(&character, |(key, _, _)| *key)
        .ok()
        .map(|index| (CHARACTERS[index].1, CHARACTERS[index].2))
}

/// Output that keeps a control word apart from the letter after it.
#[derive(Default)]
struct Tex {
    output: String,
    after_control: bool,
    pending_space: bool,
}

impl Tex {
    fn raw(&mut self, text: &str) {
        let Some(first) = text.chars().next() else {
            return;
        };
        if self.pending_space || (self.after_control && first.is_alphanumeric()) {
            self.output.push(' ');
        }
        self.output.push_str(text);
        self.pending_space = false;
        self.after_control = false;
    }

    fn control(&mut self, command: &str) {
        self.raw(command);
        self.after_control = command != "\\ ";
    }

    fn space(&mut self) {
        self.pending_space = !self.output.is_empty();
    }
}

fn render(expressions: &[Expression]) -> String {
    let mut tex = Tex::default();
    for expression in expressions {
        write_expression(expression, &mut tex, true);
    }
    tex.output
}

pub(super) fn write(expressions: &[Expression]) -> String {
    match expressions {
        [single] => in_braces_content(single),
        _ => render(expressions),
    }
}

/// Content for a pair of braces that the surrounding command supplies.
fn in_braces_content(expression: &Expression) -> String {
    match expression {
        Expression::Group(parts) => write(parts),
        Expression::Character(character) => {
            let Some((text, _)) = look_up(*character) else {
                return render(std::slice::from_ref(expression));
            };
            // A styled letter brings braces of its own only next to others.
            match text
                .strip_prefix("{\\")
                .and_then(|rest| rest.strip_suffix('}'))
            {
                Some(rest) => format!("\\{rest}"),
                None => text.to_owned(),
            }
        }
        _ => render(std::slice::from_ref(expression)),
    }
}

fn braced(command: &str, expression: &Expression) -> String {
    format!("{command}{{{}}}", in_braces_content(expression))
}

fn escape_text(text: &str) -> String {
    let mut output = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        let command = match character {
            '#' | '$' | '%' | '&' | '_' | '{' | '}' => {
                output.push('\\');
                output.push(character);
                continue;
            }
            '\\' => "\\textbackslash",
            '~' => "\\textasciitilde",
            '^' => "\\textasciicircum",
            _ => {
                output.push(character);
                continue;
            }
        };
        output.push_str(command);
        if characters.peek().is_some_and(|next| next.is_alphanumeric()) {
            output.push(' ');
        }
    }
    output
}

fn style_command(style: TextStyle) -> &'static str {
    match style {
        TextStyle::Bold => "\\mathbf",
        TextStyle::Italic => "\\mathit",
        TextStyle::Script => "\\mathcal",
        TextStyle::Fraktur => "\\mathfrak",
        TextStyle::DoubleStruck => "\\mathbb",
        TextStyle::SansSerif => "\\mathsf",
        TextStyle::Monospace => "\\mathtt",
    }
}

fn is_single(expression: &Expression) -> bool {
    match expression {
        Expression::Character(character) => {
            look_up(*character).is_none_or(|(_, class)| class != Class::Space)
        }
        Expression::Styled(_, parts) => matches!(parts.as_slice(), [part] if is_single(part)),
        _ => false,
    }
}

/// Command for an accent mark, given whether it covers one character.
fn accent_command(mark: char, single: bool) -> Option<&'static str> {
    Some(match mark {
        '`' | '\u{300}' => "\\grave",
        '´' | '\u{301}' => "\\acute",
        '^' => "\\hat",
        'ˆ' | '\u{302}' => {
            if single {
                "\\hat"
            } else {
                "\\widehat"
            }
        }
        '˜' | '\u{303}' => {
            if single {
                "\\tilde"
            } else {
                "\\widetilde"
            }
        }
        '‾' | '\u{304}' => "\\bar",
        '¯' | '\u{305}' => "\\overline",
        '˘' | '\u{306}' => "\\breve",
        '\u{307}' => "\\dot",
        '\u{308}' => "\\ddot",
        '°' | '\u{30a}' => "\\mathring",
        'ˇ' | '\u{30c}' => "\\check",
        '\u{20d6}' => "\\overleftarrow",
        '\u{20d7}' => {
            if single {
                "\\vec"
            } else {
                "\\overrightarrow"
            }
        }
        '\u{20db}' => "\\dddot",
        '\u{20dc}' => "\\ddddot",
        '\u{23b4}' => "\\overbracket",
        '\u{23de}' => "\\overbrace",
        _ => return None,
    })
}

/// Whether limits go below and above the expression itself.
fn takes_limits(expression: &Expression) -> bool {
    match expression {
        Expression::Function(_) => true,
        Expression::Character(character) => {
            look_up(*character).is_some_and(|(_, class)| class == Class::Operator)
        }
        _ => false,
    }
}

/// A delimiter as `\left` and `\right` take it, or what stands beside an
/// empty one when TeX has no such delimiter.
fn fence(mark: Option<char>) -> Result<String, String> {
    let Some(mark) = mark else {
        return Err("\\ ".to_owned());
    };
    match mark {
        '(' | ')' | '|' | '.' => Ok(mark.to_string()),
        '⌜' | '⌝' => Ok(format!(" {mark}")),
        '[' | ']' | '{' | '}' | '‖' | '⌈' | '⌉' | '⌊' | '⌋' | '〈' | '〉' | '⟨' | '⟩' => {
            Ok(look_up(mark).map_or("", |(tex, _)| tex).to_owned())
        }
        _ => Err(look_up(mark).map_or_else(|| mark.to_string(), |(tex, _)| tex.to_owned())),
    }
}

/// Content that ordinary parentheses fit around.
fn is_flat(expression: &Expression) -> bool {
    match expression {
        Expression::Number(_) => true,
        Expression::Character(character) => look_up(*character).is_none_or(|(_, class)| {
            matches!(class, Class::Ordinary | Class::Relation | Class::Space)
        }),
        Expression::Group(parts) => parts.iter().all(is_flat),
        _ => false,
    }
}

fn write_script_base(base: &Expression, tex: &mut Tex) {
    match base {
        Expression::Script(..)
        | Expression::Accent(..)
        | Expression::Overline(_)
        | Expression::Underline(_) => {
            let inner = render(std::slice::from_ref(base));
            tex.raw(&format!("{{{inner}}}"));
        }
        _ => write_expression(base, tex, true),
    }
}

fn write_expression(expression: &Expression, tex: &mut Tex, spaced: bool) {
    match expression {
        Expression::Number(number) => tex.raw(number),
        Expression::Function(name) => tex.control(&format!("\\{name}")),
        Expression::Text(text) => tex.raw(&format!("\\text{{{}}}", escape_text(text))),
        Expression::Character(character) => write_character(*character, tex, spaced),
        Expression::Styled(style, parts) => {
            tex.raw(&format!("{}{{{}}}", style_command(*style), write(parts)));
        }
        Expression::Group(parts) => tex.raw(&format!("{{{}}}", render(parts))),
        Expression::Fraction(top, bottom) => {
            tex.raw(&braced(&braced("\\frac", top), bottom));
        }
        Expression::Binomial(top, bottom) => {
            tex.raw(&braced(&braced("\\binom", top), bottom));
        }
        Expression::Script(base, sub, sup) => {
            if let Some(base) = base {
                write_script_base(base, tex);
            }
            // A script belongs to the base, however the base is spaced.
            tex.pending_space = false;
            if sub.is_none() && sup.as_deref() == Some(&Expression::Character('′')) {
                tex.raw("'");
                return;
            }
            if let Some(sub) = sub {
                tex.raw(&braced("_", sub));
            }
            if let Some(sup) = sup {
                tex.raw(&braced("^", sup));
            }
        }
        Expression::Under(base, limit) => {
            if takes_limits(base) {
                write_expression(base, tex, spaced);
                tex.raw(&braced("_", limit));
            } else {
                tex.raw(&braced(&braced("\\underset", limit), base));
            }
        }
        Expression::Over(base, limit) => {
            if takes_limits(base) {
                write_expression(base, tex, spaced);
                tex.raw(&braced("^", limit));
            } else {
                tex.raw(&braced(&braced("\\overset", limit), base));
            }
        }
        Expression::Accent(mark, base) => match mark {
            Some('\u{33f}') => {
                tex.raw(&format!("\\overline{{{}}}", braced("\\overline", base)));
            }
            Some(mark) if accent_command(*mark, true).is_some() => {
                let command = accent_command(*mark, is_single(base)).unwrap_or_default();
                tex.raw(&braced(command, base));
            }
            _ => {
                let mark = mark.map_or_else(|| group(vec![]), Expression::Character);
                tex.raw(&braced(&braced("\\overset", &mark), base));
            }
        },
        Expression::Overline(base) => tex.raw(&braced("\\overline", base)),
        Expression::Underline(base) => tex.raw(&braced("\\underline", base)),
        Expression::Root(degree, base) => {
            let command = match degree {
                Some(degree) => {
                    format!("\\sqrt[{}]", render(std::slice::from_ref(&**degree)))
                }
                None => "\\sqrt".to_owned(),
            };
            tex.raw(&braced(&command, base));
        }
        Expression::Delimited {
            open,
            separator,
            close,
            parts,
        } => write_delimited(*open, *separator, *close, parts, tex),
        Expression::Matrix(rows) => write_rows("matrix", rows, tex),
        Expression::Aligned(rows) => {
            let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
            match columns {
                0 => write_rows("matrix", &[], tex),
                2 => write_rows("aligned", rows, tex),
                _ => {
                    let alignment = "rl".chars().cycle().take(columns).collect::<String>();
                    tex.raw(&format!("\\begin{{array}}{{{alignment}}}\n"));
                    write_row_content(rows, tex);
                    tex.raw("\\end{array}");
                }
            }
        }
        Expression::Boxed(base) => tex.raw(&braced("\\boxed", base)),
        Expression::Phantom(base) => tex.raw(&braced("\\phantom", base)),
    }
}

fn write_character(character: char, tex: &mut Tex, spaced: bool) {
    let Some((text, class)) = look_up(character) else {
        match character {
            ' ' | '\t' => tex.control("\\ "),
            _ => tex.raw(character.encode_utf8(&mut [0; 4])),
        }
        return;
    };
    let relation = class == Class::Relation && spaced;
    if relation {
        tex.space();
    }
    if text.starts_with('\\') && (!text.ends_with('}') || text.starts_with("\\mspace")) {
        tex.control(text);
    } else {
        tex.raw(text);
    }
    if relation {
        tex.space();
    }
}

fn write_row_content(rows: &[Vec<Expression>], tex: &mut Tex) {
    let rows = rows
        .iter()
        .map(|row| {
            row.iter()
                .map(in_braces_content)
                .collect::<Vec<_>>()
                .join(" & ")
        })
        .collect::<Vec<_>>();
    if !rows.is_empty() {
        tex.raw(&format!("{}\n", rows.join(" \\\\\n")));
    }
}

fn write_rows(environment: &str, rows: &[Vec<Expression>], tex: &mut Tex) {
    tex.raw(&format!("\\begin{{{environment}}}\n"));
    write_row_content(rows, tex);
    tex.raw(&format!("\\end{{{environment}}}"));
}

fn write_delimited(
    open: Option<char>,
    separator: Option<char>,
    close: Option<char>,
    parts: &[Expression],
    tex: &mut Tex,
) {
    if let [Expression::Group(content)] = parts
        && let [Expression::Matrix(rows)] = content.as_slice()
    {
        let environment = match (open, close) {
            (Some('('), Some(')')) => Some("pmatrix"),
            (Some('['), Some(']')) => Some("bmatrix"),
            (Some('{'), Some('}')) => Some("Bmatrix"),
            _ => None,
        };
        if let Some(environment) = environment {
            write_rows(environment, rows, tex);
            return;
        }
    }
    let is_plain = |mark: Option<char>| matches!(mark, Some('(' | ')' | '[' | ']' | '|'));
    if is_plain(open) && is_plain(close) && parts.len() == 1 && parts.iter().all(is_flat) {
        for mark in [open, None, close] {
            match mark {
                Some(mark) => write_character(mark, tex, false),
                None => {
                    if let Some(Expression::Group(content)) = parts.first() {
                        for expression in content {
                            write_expression(expression, tex, true);
                        }
                    }
                }
            }
        }
        return;
    }
    match fence(open) {
        Ok(mark) => tex.raw(&format!("\\left{mark} ")),
        Err(text) => {
            tex.raw("\\left. ");
            write_fence_text(&text, tex);
        }
    }
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            match fence(separator) {
                Ok(mark) => tex.raw(&format!(" \\middle{mark} ")),
                Err(text) => write_fence_text(&text, tex),
            }
        }
        if let Expression::Group(content) = part {
            tex.raw(&render(content));
        }
    }
    match fence(close) {
        Ok(mark) => {
            tex.raw(&format!(" \\right{mark}"));
            tex.after_control = mark.starts_with('\\');
        }
        Err(text) => {
            tex.raw(" \\right.");
            write_fence_text(&text, tex);
        }
    }
}

fn write_fence_text(text: &str, tex: &mut Tex) {
    if text.starts_with('\\') {
        tex.control(text);
    } else {
        tex.raw(text);
    }
}
