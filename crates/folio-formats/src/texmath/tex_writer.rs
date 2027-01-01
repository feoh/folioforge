//! TeX output.
use super::{
    Array, Class, ColumnAlignment, Expr, FractionKind, Limits, Strike, Style,
    mathml_reader::{accent_command, is_function},
    symbols::{COMMANDS, Meaning, TEX_NAMES},
};

pub(super) fn render(sequence: &[Expr]) -> String {
    let mut writer = TexWriter::default();
    writer.sequence(sequence);
    writer.finish()
}

fn tex_name(character: char) -> Option<&'static str> {
    TEX_NAMES
        .binary_search_by(|(symbol, _)| symbol.cmp(&character))
        .ok()
        .map(|index| TEX_NAMES[index].1)
}

fn symbol_text(text: &str) -> String {
    let mut writer = TexWriter::default();
    writer.symbols(text);
    writer.finish()
}

/// What a command at the end of a text would do to the next character.
#[derive(Clone, Copy)]
enum TextEnd {
    Plain,
    /// It would absorb a letter.
    Command,
    /// Pandoc parts it from digits and from all beyond ASCII, too.
    SpacedCommand,
}

fn escape_text(text: &str) -> String {
    let mut out = String::new();
    let mut end = TextEnd::Plain;
    for character in text.chars() {
        let (piece, next_end) = match character {
            '%' => ("\\%", TextEnd::Plain),
            '$' => ("\\$", TextEnd::Plain),
            '_' => ("\\_", TextEnd::Plain),
            '{' => ("\\{", TextEnd::Plain),
            '}' => ("\\}", TextEnd::Plain),
            '&' => ("\\&", TextEnd::Plain),
            '#' => ("\\#", TextEnd::Plain),
            '\\' => ("\\textbackslash", TextEnd::SpacedCommand),
            '~' => ("\\textasciitilde", TextEnd::SpacedCommand),
            '^' => ("\\textasciicircum", TextEnd::Command),
            '\u{a0}' => ("~", TextEnd::Plain),
            '\u{2001}' | '\u{2003}' => ("\\quad", TextEnd::SpacedCommand),
            '\u{2004}' => ("\\;", TextEnd::Plain),
            '\u{2005}' => ("\\:", TextEnd::Plain),
            '\u{2006}' | '\u{200a}' => ("\\,", TextEnd::Plain),
            '\u{200b}' => ("\\!", TextEnd::Plain),
            _ => {
                let needs_space = match end {
                    TextEnd::Plain => false,
                    TextEnd::Command => character.is_alphabetic(),
                    TextEnd::SpacedCommand => {
                        character.is_ascii_alphanumeric() || !character.is_ascii()
                    }
                };
                if needs_space {
                    out.push(' ');
                }
                out.push(character);
                end = TextEnd::Plain;
                continue;
            }
        };
        out.push_str(piece);
        end = next_end;
    }
    out
}

/// Whether an accent must span more than one character.
fn is_wide(base: &Expr) -> bool {
    match base {
        Expr::Identifier(text) | Expr::Number(text) => text.chars().count() > 1,
        Expr::Styled(_, children) => children.iter().any(is_wide) || children.len() > 1,
        Expr::Symbol(..) => false,
        _ => true,
    }
}

fn takes_limits(expression: &Expr) -> bool {
    match expression {
        Expr::Function(_) => true,
        Expr::Symbol(_, text) => {
            text.chars()
                .all(|character| matches!(character, '∫'..='∳' | '⨌'))
                || COMMANDS.iter().any(|(_, symbol, meaning)| {
                    symbol == text && *meaning == Meaning::LimitOperator
                })
        }
        _ => false,
    }
}

/// Whether delimiters around this content can stay at their natural size.
fn is_flat(content: &[Expr]) -> bool {
    content.iter().all(|expression| match expression {
        Expr::Number(_) | Expr::Identifier(_) | Expr::Space(_) => true,
        Expr::Symbol(Class::Binary, _) => true,
        Expr::Symbol(_, text) => !text
            .chars()
            .any(|character| character == '|' || super::symbols::STRETCHY.contains(character)),
        _ => false,
    })
}

#[derive(Default)]
struct TexWriter {
    out: String,
    /// The output ends in a control sequence that would absorb a letter.
    after_command: bool,
}

impl TexWriter {
    fn finish(self) -> String {
        let trimmed = self.out.trim_end_matches(' ');
        // `\ ` is a space that must survive trimming.
        if trimmed.ends_with('\\') && !trimmed.ends_with("\\\\") {
            format!("{trimmed} ")
        } else {
            trimmed.to_owned()
        }
    }

    fn push(&mut self, piece: &str) {
        if piece.is_empty() {
            return;
        }
        let is_absorbed = |next: char| next.is_ascii_alphanumeric() || !next.is_ascii();
        if self.after_command && piece.starts_with(is_absorbed) {
            self.out.push(' ');
        }
        self.out.push_str(piece);
        let tail = &piece[piece.rfind('\\').unwrap_or(piece.len())..];
        self.after_command = match tail.chars().nth(1) {
            None => false,
            Some(first) if first.is_ascii_alphabetic() => tail[1..]
                .chars()
                .all(|character| character.is_ascii_alphabetic()),
            Some(_) => tail.chars().count() == 2 && !tail.ends_with(' '),
        };
    }

    fn symbols(&mut self, text: &str) {
        for character in text.chars() {
            // Spaces of a fixed width, which need no gap after them.
            let space = match character {
                '\u{2004}' => "\\;",
                '\u{2005}' => "\\:",
                '\u{2006}' | '\u{200a}' => "\\,",
                '\u{200b}' => "\\hspace{0pt}",
                _ => {
                    match tex_name(character) {
                        Some(name) => self.push(name),
                        None => match character {
                            ' ' => self.push("\\ "),
                            '\u{a0}' => self.push("~"),
                            '\u{2001}' | '\u{2003}' => self.push("\\quad"),
                            '\u{2009}' => self.push("\\,"),
                            _ => self.push(character.encode_utf8(&mut [0; 4])),
                        },
                    }
                    continue;
                }
            };
            self.out.push_str(space);
            self.after_command = false;
        }
    }

    fn gap(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with(' ') {
            self.out.push(' ');
        }
        self.after_command = false;
    }

    fn braced(&mut self, command: &str, content: &Expr) {
        self.push(&format!("{command}{{{}}}", render(content.sequence())));
    }

    fn sequence(&mut self, sequence: &[Expr]) {
        for expression in sequence {
            match expression {
                Expr::Identifier(text) => {
                    let name = symbol_text(text);
                    if sequence.len() == 1 {
                        let bare = name
                            .strip_prefix("{\\math")
                            .and_then(|rest| rest.strip_suffix('}'))
                            .map(|rest| format!("\\math{rest}"));
                        match bare {
                            Some(bare) => self.push(&bare),
                            None => self.symbols(text),
                        }
                    } else if text.chars().count() > 1 && !text.ends_with('\u{338}') {
                        self.push(&format!("{{{name}}}"));
                    } else {
                        self.symbols(text);
                    }
                }
                other => self.expression(other),
            }
        }
    }

    fn base(&mut self, base: &Expr) {
        match base {
            Expr::Number(_)
            | Expr::Function(_)
            | Expr::Symbol(..)
            | Expr::Styled(..)
            | Expr::Text(..)
            | Expr::Fraction(..)
            | Expr::Array(_) => self.expression_piece(base),
            Expr::Identifier(text) if text.chars().count() <= 1 => self.symbols(text),
            Expr::Group(children) if children.is_empty() => self.push("{}"),
            Expr::Delimited(..) => self.expression_piece(base),
            _ => {
                let content = render(base.sequence());
                self.push(&format!("{{{content}}}"));
            }
        }
    }

    /// An expression without the space an operator would put around itself.
    fn expression_piece(&mut self, expression: &Expr) {
        let piece = render(std::slice::from_ref(expression));
        self.push(&piece);
    }

    fn fence(text: &str) -> String {
        match text {
            "" => ".".to_owned(),
            "‖" => "\\|".to_owned(),
            text => symbol_text(text),
        }
    }

    fn delimited(&mut self, open: &str, content: &[Expr], close: &str) {
        if let [Expr::Array(array)] = content {
            let centered = array
                .columns
                .iter()
                .all(|column| *column == ColumnAlignment::Center);
            let left = array
                .columns
                .iter()
                .all(|column| *column == ColumnAlignment::Left);
            let environment = match (open, close) {
                ("(", ")") if centered => Some("pmatrix"),
                ("[", "]") if centered => Some("bmatrix"),
                ("{", "}") if centered => Some("Bmatrix"),
                ("∣", "∣") if centered => Some("vmatrix"),
                ("∥", "∥") if centered => Some("Vmatrix"),
                ("{", "") if left && array.columns.len() == 2 => Some("cases"),
                _ => None,
            };
            if let Some(environment) = environment {
                self.environment(environment, "", array);
                return;
            }
        }
        let natural = matches!(open, "(" | "[" | "|") && matches!(close, ")" | "]" | "|");
        if natural && is_flat(content) {
            self.push(&symbol_text(open));
            self.sequence(content);
            self.push(&symbol_text(close));
            return;
        }
        self.push(&format!("\\left{}", Self::fence(open)));
        self.gap();
        self.sequence(content);
        self.gap();
        self.push(&format!("\\right{}", Self::fence(close)));
    }

    fn environment(&mut self, name: &str, arguments: &str, array: &Array) {
        let mut rows = String::new();
        for (index, row) in array.rows.iter().enumerate() {
            if index > 0 {
                if !rows.ends_with(' ') {
                    rows.push(' ');
                }
                rows.push_str("\\\\\n");
            }
            for (column, cell) in row.iter().enumerate() {
                if column > 0 {
                    rows.push_str(if rows.ends_with(' ') { "& " } else { " & " });
                }
                let is_spaced = |expression: Option<&Expr>| matches!(expression, Some(Expr::Symbol(class, _)) if class.is_spaced());
                if is_spaced(cell.first()) && !rows.ends_with(' ') {
                    rows.push(' ');
                }
                rows.push_str(&render(cell));
                if is_spaced(cell.last()) {
                    rows.push(' ');
                }
            }
        }
        if !array.rows.is_empty() {
            rows.push('\n');
        }
        self.push(&format!(
            "\\begin{{{name}}}{arguments}\n{rows}\\end{{{name}}}"
        ));
    }

    fn styled(&mut self, style: Style, children: &[Expr]) {
        let command = match style {
            Style::Normal => "\\mathrm",
            Style::Bold | Style::BoldItalic => "\\mathbf",
            Style::Italic => "\\mathit",
            Style::Monospace => "\\mathtt",
            Style::SansSerif => "\\mathsf",
            Style::BoldSansSerif => "\\mathbfsfup",
            Style::SansSerifItalic => "\\mathsfit",
            Style::SansSerifBoldItalic => "\\mathbfsfit",
            Style::BoldScript => "\\mathbfscr",
            Style::BoldFraktur => "\\mathbffrak",
            Style::DoubleStruck => "\\mathbb",
            Style::Script => "\\mathcal",
            Style::Fraktur => "\\mathfrak",
        };
        self.push(&format!("{command}{{{}}}", render(children)));
    }

    fn script(&mut self, mark: char, script: &Expr) {
        if mark == '^'
            && let Expr::Symbol(Class::Operator, text) = script
            && text == "′"
        {
            self.push("'");
            return;
        }
        if let Expr::Array(array) = script
            && array.columns == [ColumnAlignment::Center]
        {
            let lines: Vec<_> = array
                .rows
                .iter()
                .map(|row| render(row.first().map_or(&[], Vec::as_slice)))
                .collect();
            self.push(&format!("{mark}{{\\substack{{{}}}}}", lines.join(" \\\\ ")));
            return;
        }
        self.push(&format!("{mark}{{{}}}", render(script.sequence())));
    }

    fn expression(&mut self, expression: &Expr) {
        match expression {
            Expr::Number(text) | Expr::Identifier(text) => self.symbols(text),
            Expr::Function(text) if is_function(text) => self.push(&format!("\\{text}")),
            Expr::Function(text) => {
                self.push(&format!("\\operatorname{{{}}}", symbol_text(text)));
            }
            Expr::Symbol(Class::Relation | Class::Binary, text) => {
                self.gap();
                self.push(&symbol_text(text));
                self.gap();
            }
            Expr::Symbol(_, text) | Expr::Middle(text) if text == "‖" => self.push("\\|"),
            Expr::Middle(text) => {
                self.gap();
                self.push(&format!("\\middle{}", symbol_text(text)));
                self.gap();
            }
            Expr::Symbol(Class::Operator, text) if text == "′" => self.push("'"),
            Expr::Symbol(_, text) => self.symbols(text),
            Expr::Space(thousandths) => {
                let command = match thousandths {
                    0 => {
                        self.after_command = true;
                        return;
                    }
                    167 => "\\,".to_owned(),
                    222 => "\\ ".to_owned(),
                    278 => "\\;".to_owned(),
                    -167 => "\\!".to_owned(),
                    1000 => "\\quad".to_owned(),
                    2000 => "\\qquad".to_owned(),
                    other => {
                        let units = (f64::from(*other) * 18.0 / 1000.0).round();
                        self.push(&format!("\\mspace{{{units}mu}}"));
                        self.after_command = true;
                        return;
                    }
                };
                self.push(&command);
            }
            Expr::Group(children) => {
                let content = render(children);
                self.push(&format!("{{{content}}}"));
            }
            Expr::Delimited(open, content, close) => self.delimited(open, content, close),
            Expr::Script { base, sub, sup } => {
                if matches!(base.as_ref(), Expr::Symbol(class, _) if class.is_spaced()) {
                    self.gap();
                }
                self.base(base);
                if let Some(sub) = sub {
                    self.script('_', sub);
                }
                if let Some(sup) = sup {
                    self.script('^', sup);
                }
            }
            Expr::Stacked {
                limits,
                base,
                under,
                over,
            } => {
                if takes_limits(base) {
                    match base.as_ref() {
                        Expr::Function(name)
                            if *limits == Limits::Movable && !is_function(name) =>
                        {
                            self.push(&format!("\\operatorname*{{{}}}", symbol_text(name)));
                        }
                        base => self.base(base),
                    }
                    if *limits == Limits::Fixed {
                        self.push("\\limits");
                    }
                    if let Some(under) = under {
                        self.script('_', under);
                    }
                    if let Some(over) = over {
                        self.script('^', over);
                    }
                    return;
                }
                let mut content = render(base.sequence());
                if let Some(over) = over {
                    content = format!("\\overset{{{}}}{{{content}}}", render(over.sequence()));
                }
                if let Some(under) = under {
                    content = format!("\\underset{{{}}}{{{content}}}", render(under.sequence()));
                }
                self.push(&content);
            }
            Expr::Accent { above, mark, base } => {
                let mark = super::shown_mark(mark);
                let command = match accent_command(mark, *above) {
                    None if *above && mark == "→" && is_wide(base) => "\\overrightarrow",
                    None if *above && mark == "→" => "\\vec",
                    Some("\\hat") if mark == "\u{302}" && is_wide(base) => "\\widehat",
                    Some("\\tilde") if is_wide(base) => "\\widetilde",
                    Some(command) => command,
                    None => {
                        self.push(&format!(
                            "\\{}{{{}}}{{{}}}",
                            if *above { "overset" } else { "underset" },
                            symbol_text(mark),
                            render(base.sequence())
                        ));
                        return;
                    }
                };
                self.braced(command, base);
            }
            Expr::Fraction(FractionKind::NoLine, upper, lower) => self.push(&format!(
                "\\binom{{{}}}{{{}}}",
                render(upper.sequence()),
                render(lower.sequence())
            )),
            Expr::Fraction(kind, numerator, denominator) => self.push(&format!(
                "{}{{{}}}{{{}}}",
                match kind {
                    FractionKind::Text => "\\tfrac",
                    FractionKind::Display => "\\dfrac",
                    _ => "\\frac",
                },
                render(numerator.sequence()),
                render(denominator.sequence())
            )),
            Expr::Root(None, radicand) => self.braced("\\sqrt", radicand),
            Expr::Root(Some(index), radicand) => {
                self.braced(
                    &format!("\\sqrt[{}]", render(std::slice::from_ref(index))),
                    radicand,
                );
            }
            Expr::Scaled(percent, inner) => {
                self.push(match percent {
                    120 => "\\big",
                    180 => "\\Big",
                    240 => "\\bigg",
                    _ => "\\Bigg",
                });
                self.expression(inner);
            }
            Expr::Array(array) => {
                let alternating = array.columns.len() % 2 == 0
                    && array.columns.iter().enumerate().all(|(index, column)| {
                        *column
                            == if index % 2 == 0 {
                                ColumnAlignment::Right
                            } else {
                                ColumnAlignment::Left
                            }
                    });
                let centered = array
                    .columns
                    .iter()
                    .all(|column| *column == ColumnAlignment::Center);
                if centered {
                    self.environment("matrix", "", array);
                } else if alternating {
                    self.environment("aligned", "", array);
                } else {
                    let columns: String = array
                        .columns
                        .iter()
                        .map(|column| match column {
                            ColumnAlignment::Left => 'l',
                            ColumnAlignment::Center => 'c',
                            ColumnAlignment::Right => 'r',
                        })
                        .collect();
                    self.environment("array", &format!("{{{columns}}}"), array);
                }
            }
            Expr::Text(_, text) if text.is_empty() => {}
            Expr::Text(style, text) => {
                let command = match style {
                    Style::Bold | Style::BoldItalic => "\\textbf",
                    Style::Italic => "\\textit",
                    Style::Monospace => "\\texttt",
                    _ => "\\text",
                };
                self.push(&format!("{command}{{{}}}", escape_text(text)));
            }
            Expr::Styled(style, children) => match (style, children.as_slice()) {
                // `\mathbf` is upright by itself.
                (Style::Normal, [bold @ Expr::Styled(Style::Bold, _)]) => self.expression(bold),
                _ => self.styled(*style, children),
            },
            Expr::Boxed(inner) => self.braced("\\boxed", inner),
            Expr::Phantom(inner) => self.braced("\\phantom", inner),
            Expr::Struck(strike, inner) => {
                let command = match strike {
                    Strike::Up => "\\cancel",
                    Strike::Down => "\\bcancel",
                    Strike::Cross => "\\xcancel",
                };
                self.braced(command, inner);
            }
        }
    }
}
