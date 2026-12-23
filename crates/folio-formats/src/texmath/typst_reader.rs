//! TeX from evaluated Typst math content.
use super::{
    Array, Class, ColumnAlignment, Expr, FractionKind, Limits, MAX_DEPTH, Style,
    mathml_reader::identifier,
    symbols::{CHARACTERS, COMMANDS, Meaning, SPACED, STRETCHY},
    tex_writer,
};
use crate::typst::reader::value::{Content, Element, Length, Node, Unit, Value};

type Converted<T> = Result<T, String>;

/// Convert the body of an equation.
pub(crate) fn content_to_tex(content: &Content) -> Converted<String> {
    let mut reader = Reader { budget: 1_000_000 };
    Ok(tex_writer::render(&reader.sequence(content, 0)?))
}

struct Reader {
    budget: usize,
}

fn group(sequence: Vec<Expr>) -> Box<Expr> {
    Box::new(Expr::from_sequence(sequence))
}

fn symbol(class: Class, text: &str) -> Expr {
    Expr::Symbol(class, text.to_owned())
}

/// Class of an operator character. Arrows count as binary because, unlike the
/// relations of MathML, they never grow with the delimiters around them.
fn operator_class(character: char) -> Class {
    let known = COMMANDS
        .iter()
        .map(|(_, symbol, meaning)| (*symbol, *meaning))
        .chain(
            CHARACTERS
                .iter()
                .map(|(_, symbol, meaning)| (*symbol, *meaning)),
        )
        .find(|(symbol, meaning)| {
            symbol.starts_with(character)
                && symbol.len() == character.len_utf8()
                && matches!(meaning, Meaning::Symbol(_))
        });
    if STRETCHY.contains(character) && character != '∕' {
        return Class::Binary;
    }
    if !SPACED.contains(character) && !matches!(character, '⋮' | '⋱' | '⋰') {
        return Class::Ordinary;
    }
    match known {
        Some((_, Meaning::Symbol(Class::Binary))) => Class::Binary,
        _ => Class::Relation,
    }
}

/// Whether scripts of a base go above and below it.
fn is_relation(base: &[Expr]) -> bool {
    match base {
        [Expr::Symbol(Class::Relation, _)] => true,
        [Expr::Symbol(Class::Binary, text)] => text.chars().all(|c| STRETCHY.contains(c)),
        _ => false,
    }
}

fn text(source: &str) -> Vec<Expr> {
    let mut characters = source.chars();
    let (first, second) = (characters.next(), characters.next());
    vec![match (first, second) {
        (None, _) => return Vec::new(),
        (Some('\'' | '′'), None) => symbol(Class::Operator, "′"),
        (Some('\u{2004}'), None) => symbol(Class::Ordinary, "\u{2004}"),
        (Some('\u{2005}'), None) => symbol(Class::Ordinary, "\u{205f}"),
        (Some('\u{2003}'), None) => Expr::Space(1000),
        (Some('\u{2009}'), None) => Expr::Space(167),
        (Some('\u{200a}' | '\u{2006}'), None) => symbol(Class::Ordinary, "\u{200a}"),
        (Some(' '), None) => Expr::Space(222),
        (Some(character), None) if character.is_numeric() => Expr::Number(source.to_owned()),
        (Some(character), None) if character.is_alphabetic() => identifier(source, None),
        (Some(character), None) => Expr::Symbol(operator_class(character), source.to_owned()),
        (Some('\u{a0}'), Some('|')) => symbol(Class::Ordinary, source),
        _ if source.contains(|character: char| character.is_ascii_digit()) => {
            Expr::Number(source.to_owned())
        }
        _ => Expr::Text(Style::Normal, source.to_owned()),
    }]
}

/// Width of a horizontal space in thousandths of an em.
fn width(length: &Length) -> i32 {
    let ems = match length.single() {
        Some((amount, Unit::Em)) => amount,
        Some((amount, Unit::Pt)) => amount / 12.0,
        _ => 1.0 / 3.0,
    };
    let units = (ems * 18.0).floor().clamp(-1e4, 1e4);
    (units * 1000.0 / 18.0).round() as i32
}

fn delimiters(value: Option<&Value>) -> (&'static str, &'static str) {
    match value.and_then(Value::text).as_deref().map(str::trim) {
        Some("[") => ("[", "]"),
        Some("{") => ("{", "}"),
        Some("|") => ("|", "|"),
        Some("||" | "‖") => ("∥", "∥"),
        _ => ("(", ")"),
    }
}

/// Split on alignment points or, for `None`, on line breaks.
fn split<'a>(nodes: &'a [Node], element: &str) -> Vec<&'a [Node]> {
    nodes
        .split(|node| matches!(node, Node::Element(found) if found.name == element))
        .collect()
}

fn array(columns: Vec<ColumnAlignment>, rows: Vec<Vec<Vec<Expr>>>) -> Expr {
    Expr::Array(Array {
        columns,
        aligned: false,
        rows,
    })
}

impl Reader {
    fn sequence(&mut self, nodes: &[Node], depth: usize) -> Converted<Vec<Expr>> {
        if depth >= MAX_DEPTH {
            return Err("math exceeds the nesting limit".to_owned());
        }
        let breaks = |name: &str| {
            nodes
                .iter()
                .any(|node| matches!(node, Node::Element(element) if element.name == name))
        };
        if breaks("linebreak") || breaks("math.alignpoint") {
            return self.lines(nodes, depth);
        }
        let mut output = Vec::new();
        for node in nodes {
            self.budget = self
                .budget
                .checked_sub(1)
                .ok_or("math exceeds the size limit")?;
            match node {
                Node::Text(source) | Node::Raw(source) => output.extend(text(source)),
                Node::Label(_) => {}
                Node::Element(element) => output.extend(self.element(element, depth + 1)?),
            }
        }
        Ok(output)
    }

    fn lines(&mut self, nodes: &[Node], depth: usize) -> Converted<Vec<Expr>> {
        let mut lines = split(nodes, "linebreak");
        if lines.len() > 1 && lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        let mut rows = Vec::new();
        for line in lines {
            let mut cells = Vec::new();
            for cell in split(line, "math.alignpoint") {
                cells.push(self.sequence(cell, depth + 1)?);
            }
            if cells.len() > 1 && cells.last().is_some_and(Vec::is_empty) {
                cells.pop();
            }
            rows.push(cells);
        }
        let count = rows.iter().map(Vec::len).max().unwrap_or(0);
        if count == 1
            && split(nodes, "math.alignpoint").len() == 1
            && let [row] = rows.as_mut_slice()
            && let Some(cell) = row.pop()
        {
            return Ok(cell);
        }
        let columns = (0..count)
            .map(|index| match index % 2 {
                0 => ColumnAlignment::Right,
                _ => ColumnAlignment::Left,
            })
            .collect();
        Ok(vec![array(columns, rows)])
    }

    fn value(&mut self, value: Option<&Value>, depth: usize) -> Converted<Vec<Expr>> {
        match value {
            None | Some(Value::None) => Ok(Vec::new()),
            Some(value) => self.sequence(&value.display(), depth),
        }
    }

    fn optional(
        &mut self,
        element: &Element,
        name: &str,
        depth: usize,
    ) -> Converted<Option<Box<Expr>>> {
        match element.field(name) {
            None | Some(Value::None) => Ok(None),
            value => self
                .value(value, depth)
                .map(|sequence| Some(group(sequence))),
        }
    }

    fn element(&mut self, element: &Element, depth: usize) -> Converted<Vec<Expr>> {
        let body = |this: &mut Self| this.value(element.field("body"), depth);
        let styled = |this: &mut Self, style: Style| -> Converted<Vec<Expr>> {
            Ok(vec![Expr::Styled(
                style,
                this.value(element.field("body"), depth)?,
            )])
        };
        let delimited = |this: &mut Self, open: &str, close: &str| -> Converted<Vec<Expr>> {
            Ok(vec![Expr::Delimited(
                open.to_owned(),
                this.value(element.field("body"), depth)?,
                close.to_owned(),
            )])
        };
        Ok(match element.name {
            "math.frac" => vec![Expr::Fraction(
                FractionKind::Normal,
                group(self.value(element.field("num"), depth)?),
                group(self.value(element.field("denom"), depth)?),
            )],
            "math.binom" => vec![Expr::Fraction(
                FractionKind::NoLine,
                group(self.value(element.field("upper"), depth)?),
                group(self.value(element.field("lower"), depth)?),
            )],
            "math.sqrt" => vec![Expr::Root(
                None,
                group(self.value(element.field("radicand"), depth)?),
            )],
            "math.root" => {
                let index = self.optional(element, "index", depth)?;
                vec![Expr::Root(
                    index,
                    group(self.value(element.field("radicand"), depth)?),
                )]
            }
            "math.attach" => self.attach(element, depth)?,
            "math.accent" => self.accent(element, depth)?,
            "math.op" => {
                let name = element
                    .field("text")
                    .and_then(Value::text)
                    .unwrap_or_default();
                vec![Expr::Function(name.trim().to_owned())]
            }
            "math.lr" => self.delimiters(element, depth)?,
            "math.abs" => delimited(self, "|", "|")?,
            "math.norm" => delimited(self, "‖", "‖")?,
            "math.floor" => delimited(self, "⌊", "⌋")?,
            "math.ceil" => delimited(self, "⌈", "⌉")?,
            "math.round" => delimited(self, "⌊", "⌉")?,
            "math.vec" => {
                let mut rows = Vec::new();
                for item in element.array("children") {
                    rows.push(vec![self.value(Some(item), depth)?]);
                }
                self.matrix(element, rows)
            }
            "math.mat" => {
                let mut rows = Vec::new();
                let given = element.array("rows");
                if given.iter().any(|row| matches!(row, Value::Array(_))) {
                    for row in given {
                        let mut cells = Vec::new();
                        if let Value::Array(items) = row {
                            for item in items.iter() {
                                cells.push(self.value(Some(item), depth)?);
                            }
                        } else {
                            cells.push(self.value(Some(row), depth)?);
                        }
                        rows.push(cells);
                    }
                } else if !given.is_empty() {
                    let mut cells = Vec::new();
                    for item in given {
                        cells.push(self.value(Some(item), depth)?);
                    }
                    rows.push(cells);
                }
                self.matrix(element, rows)
            }
            "math.cases" => {
                let mut rows = Vec::new();
                for item in element.array("children") {
                    let nodes = item.display();
                    let point = nodes.iter().position(|node| {
                        matches!(node, Node::Element(found) if found.name == "math.alignpoint")
                    });
                    rows.push(match point {
                        Some(point) => vec![
                            self.sequence(&nodes[..point], depth)?,
                            self.sequence(&nodes[point + 1..], depth)?,
                        ],
                        None => vec![self.sequence(&nodes, depth)?],
                    });
                }
                let open = match element.field("delim") {
                    None => "{",
                    delimiter => delimiters(delimiter).0,
                };
                vec![Expr::Delimited(
                    open.to_owned(),
                    vec![array(vec![ColumnAlignment::Left; 2], rows)],
                    String::new(),
                )]
            }
            "math.bold" => styled(self, Style::Bold)?,
            "math.italic" => styled(self, Style::Italic)?,
            "math.upright" | "math.serif" => {
                let content = body(self)?;
                match content.as_slice() {
                    // Bold letters are upright already.
                    [Expr::Styled(Style::Bold, _)] => content,
                    _ => vec![Expr::Styled(Style::Normal, content)],
                }
            }
            "math.sans" => styled(self, Style::SansSerif)?,
            "math.frak" => styled(self, Style::Fraktur)?,
            "math.mono" => styled(self, Style::Monospace)?,
            "math.bb" => styled(self, Style::DoubleStruck)?,
            "math.cal" => styled(self, Style::Script)?,
            "math.overline" | "overline" => self.marked(element, true, "\u{305}", depth)?,
            "math.underline" | "underline" => self.marked(element, false, "\u{332}", depth)?,
            "math.overbrace" => self.marked(element, true, "⏞", depth)?,
            "math.underbrace" => self.marked(element, false, "⏟", depth)?,
            "math.overbracket" => self.marked(element, true, "⎴", depth)?,
            "math.underbracket" => self.marked(element, false, "⎵", depth)?,
            "math.overparen" => self.stacked_mark(element, true, "⏜", depth)?,
            "math.underparen" => self.stacked_mark(element, false, "⏝", depth)?,
            "math.display" | "math.inline" | "math.script" | "math.sscript" => {
                self.value(element.field("content"), depth)?
            }
            "h" => match element.field("amount") {
                Some(Value::Length(length)) => vec![Expr::Space(width(length))],
                Some(Value::Ratio(_)) => vec![Expr::Space(333)],
                Some(other) => {
                    return Err(format!("Cannot convert {} to length", other.repr()));
                }
                None => Vec::new(),
            },
            "hide" => vec![Expr::Phantom(group(body(self)?))],
            "raw" | "image" | "v" | "parbreak" | "metadata" | "state" => Vec::new(),
            "table" | "grid" => {
                let count = match element.field("columns") {
                    Some(Value::Int(count)) => usize::try_from(*count).unwrap_or(1).max(1),
                    Some(Value::Array(items)) => items.len().max(1),
                    _ => 1,
                };
                let mut cells = Vec::new();
                for item in element.array("children") {
                    if item.is_content_like() {
                        cells.push(self.value(Some(item), depth)?);
                    }
                }
                let rows: Vec<Vec<_>> = cells.chunks(count).map(<[_]>::to_vec).collect();
                let columns = rows.iter().map(Vec::len).max().unwrap_or(1);
                vec![array(vec![ColumnAlignment::Left; columns], rows)]
            }
            _ => body(self)?,
        })
    }

    fn matrix(&self, element: &Element, rows: Vec<Vec<Vec<Expr>>>) -> Vec<Expr> {
        let (open, close) = delimiters(element.field("delim"));
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        vec![Expr::Delimited(
            open.to_owned(),
            vec![array(vec![ColumnAlignment::Center; columns], rows)],
            close.to_owned(),
        )]
    }

    fn marked(
        &mut self,
        element: &Element,
        above: bool,
        mark: &str,
        depth: usize,
    ) -> Converted<Vec<Expr>> {
        let marked = Expr::Accent {
            above,
            mark: mark.to_owned(),
            base: group(self.value(element.field("body"), depth)?),
        };
        let Some(annotation) = self.optional(element, "annotation", depth)? else {
            return Ok(vec![marked]);
        };
        let (under, over) = if above {
            (None, Some(annotation))
        } else {
            (Some(annotation), None)
        };
        Ok(vec![Expr::Stacked {
            limits: Limits::Fixed,
            base: Box::new(marked),
            under,
            over,
        }])
    }

    fn stacked_mark(
        &mut self,
        element: &Element,
        above: bool,
        mark: &str,
        depth: usize,
    ) -> Converted<Vec<Expr>> {
        let base = group(self.value(element.field("body"), depth)?);
        let mark = Some(Box::new(symbol(Class::Operator, mark)));
        let (under, over) = if above { (None, mark) } else { (mark, None) };
        Ok(vec![Expr::Stacked {
            limits: Limits::Fixed,
            base,
            under,
            over,
        }])
    }

    fn accent(&mut self, element: &Element, depth: usize) -> Converted<Vec<Expr>> {
        let base = group(self.value(element.field("base"), depth)?);
        let accent = element.field("accent");
        let name = accent.and_then(Value::text).unwrap_or_default();
        let mark = match name.as_str() {
            "^" => "^",
            "∼" | "~" => "\u{303}",
            "`" | "\u{2cb}" => "\u{300}",
            "´" => "\u{301}",
            "¯" => "\u{305}",
            "˘" => "\u{306}",
            "¨" => "\u{308}",
            "⋅" | "." | "·" | "˙" => "\u{307}",
            "\u{20db}" => "\u{20db}",
            "\u{20dc}" => "\u{20dc}",
            _ => {
                return Ok(vec![Expr::Stacked {
                    limits: Limits::Fixed,
                    base,
                    under: None,
                    over: Some(group(self.value(accent, depth)?)),
                }]);
            }
        };
        Ok(vec![Expr::Accent {
            above: true,
            mark: mark.to_owned(),
            base,
        }])
    }

    fn attach(&mut self, element: &Element, depth: usize) -> Converted<Vec<Expr>> {
        let mut limits = false;
        let mut beside = false;
        let mut base = element.content("base");
        while let Some(content) = &base {
            let [Node::Element(wrapper)] = content.as_slice() else {
                break;
            };
            match wrapper.name {
                "math.limits" => limits = true,
                "math.scripts" | "math.stretch" => beside = true,
                "math.op" => {
                    limits |= !beside && matches!(wrapper.field("limits"), Some(Value::Bool(true)));
                    break;
                }
                _ => break,
            }
            base = wrapper.content("body");
        }
        let nodes = base.as_ref().map_or(&[][..], |content| content.as_slice());
        let sequence = self.sequence(nodes, depth)?;
        limits |= !beside && is_relation(&sequence);
        let mut base = group(sequence);
        let mut output = Vec::new();
        let before = (
            self.optional(element, "bl", depth)?,
            self.optional(element, "tl", depth)?,
        );
        if before.0.is_some() || before.1.is_some() {
            output.push(Expr::Script {
                base: Box::new(Expr::Group(Vec::new())),
                sub: before.0,
                sup: before.1,
            });
        }
        let after = (
            self.optional(element, "br", depth)?,
            self.optional(element, "tr", depth)?,
        );
        if after.0.is_some() || after.1.is_some() {
            limits = true;
            base = Box::new(Expr::Script {
                base,
                sub: after.0,
                sup: after.1,
            });
        }
        let below = self.optional(element, "b", depth)?;
        let above = self.optional(element, "t", depth)?;
        output.push(match (below, above) {
            (None, None) => *base,
            (under, over) if limits => Expr::Stacked {
                limits: Limits::Fixed,
                base,
                under,
                over,
            },
            (sub, sup) => Expr::Script { base, sub, sup },
        });
        Ok(output)
    }

    /// `lr`: delimiters are the first and last characters of the body.
    fn delimiters(&mut self, element: &Element, depth: usize) -> Converted<Vec<Expr>> {
        const FENCES: &str = "()[]{}|‖⌊⌋⌈⌉⟨⟩⟦⟧";
        let mut nodes = Vec::new();
        for value in element.array("body") {
            nodes.extend(value.display().iter().cloned());
        }
        let fence = |node: Option<&Node>| match node {
            Some(Node::Text(text)) if FENCES.contains(&**text) && text.chars().count() == 1 => {
                text.to_string()
            }
            _ => String::new(),
        };
        let open = fence(nodes.first());
        let mut end = nodes.len();
        let mut close = String::new();
        if nodes.len() > 1 {
            close = fence(nodes.last());
        }
        if !close.is_empty() {
            end -= 1;
        }
        let start = usize::from(!open.is_empty());
        let body = self.sequence(&nodes[start.min(end)..end], depth)?;
        Ok(vec![Expr::Delimited(open, body, close)])
    }
}
