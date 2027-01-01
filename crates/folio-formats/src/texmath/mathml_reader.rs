//! MathML input, producing TeX.
use super::{
    Array, Class, ColumnAlignment, Expr, FractionKind, Limits, MAX_DEPTH, Strike, Style,
    symbols::{
        ACCENTS_ABOVE, ACCENTS_BELOW, CLOSING, COMMANDS, Meaning, OPENING, SPACED, STRETCHY,
    },
    tex_writer,
};

/// A MathML element. Names carry no namespace prefix.
#[derive(Clone, Debug, Default)]
pub struct MathmlNode {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    /// Character data directly inside the element.
    pub text: String,
    pub children: Vec<MathmlNode>,
}

impl MathmlNode {
    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Recover TeX from a MathML `math` element.
pub fn mathml_to_tex(math: &MathmlNode) -> Result<String, String> {
    let reader = MathmlReader;
    let sequence = reader.row(&math.children, Role::Row, 0)?;
    Ok(tex_writer::render(&sequence))
}

/// How a row of elements is used, which decides how delimiters are shown.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Role {
    Row,
    /// A script never needs growing delimiters around its arrows.
    Script,
}

enum Item {
    Plain(Expr),
    /// An operator that grows with its row.
    Stretchy(Expr),
    Open(String),
    Close(String),
    /// A bar that can open, close or divide.
    Bar(String),
}

pub(super) fn is_function(name: &str) -> bool {
    COMMANDS
        .binary_search_by(|(command, _, _)| command.cmp(&name))
        .is_ok_and(|index| {
            COMMANDS[index].1 == name
                && matches!(
                    COMMANDS[index].2,
                    Meaning::Function | Meaning::LimitFunction
                )
        })
}

fn style(name: &str) -> Option<Style> {
    Some(match name {
        "bold" | "bold-italic" | "bold-sans-serif" => Style::Bold,
        "italic" => Style::Italic,
        "script" | "bold-script" => Style::Script,
        "double-struck" => Style::DoubleStruck,
        "fraktur" | "bold-fraktur" => Style::Fraktur,
        "monospace" => Style::Monospace,
        "sans-serif" => Style::SansSerif,
        _ => return None,
    })
}

/// The plain letter behind a character of a mathematical alphabet.
fn plain_letter(character: char) -> Option<(Style, char)> {
    let block = |start: u32| {
        let offset = character as u32 - start;
        let base = if offset < 26 { 'A' } else { 'a' };
        char::from_u32(base as u32 + offset % 26)
    };
    const GREEK_VARIANTS: [char; 7] = ['∂', 'ϵ', 'ϑ', 'ϰ', 'ϕ', 'ϱ', 'ϖ'];
    let (style, letter) = match character as u32 {
        code @ 0x1d6a8..=0x1d7c9 => {
            let index = (code - 0x1d6a8) / 58;
            let offset = (code - 0x1d6a8) % 58;
            let letter = match offset {
                0..=24 => char::from_u32('Α' as u32 + offset)?,
                25 => '∇',
                26..=50 => char::from_u32('α' as u32 + offset - 26)?,
                _ => *GREEK_VARIANTS.get(offset as usize - 51)?,
            };
            (
                if index == 1 {
                    Style::Normal
                } else {
                    Style::Bold
                },
                letter,
            )
        }
        code if code < 0x1d400 => letterlike(character)?,
        code @ 0x1d400..=0x1d6a3 => {
            let index = (code - 0x1d400) / 52;
            let style = match index {
                0 | 2 => Style::Bold,
                1 => Style::Normal,
                3 | 4 => Style::Script,
                5 | 7 => Style::Fraktur,
                6 => Style::DoubleStruck,
                12 => Style::Monospace,
                _ => Style::SansSerif,
            };
            (style, block(0x1d400 + index * 52)?)
        }
        0x1d7ce..=0x1d7ff => {
            let index = (character as u32 - 0x1d7ce) / 10;
            let style = match index {
                0 | 3 => Style::Bold,
                1 => Style::DoubleStruck,
                2 => Style::SansSerif,
                _ => Style::Monospace,
            };
            (
                style,
                char::from_digit((character as u32 - 0x1d7ce) % 10, 10)?,
            )
        }
        _ => return None,
    };
    Some((style, letter))
}

/// Styled letters encoded before the mathematical alphabets were.
fn letterlike(character: char) -> Option<(Style, char)> {
    Some(match character {
        'ℂ' => (Style::DoubleStruck, 'C'),
        'ℍ' => (Style::DoubleStruck, 'H'),
        'ℕ' => (Style::DoubleStruck, 'N'),
        'ℙ' => (Style::DoubleStruck, 'P'),
        'ℚ' => (Style::DoubleStruck, 'Q'),
        'ℝ' => (Style::DoubleStruck, 'R'),
        'ℤ' => (Style::DoubleStruck, 'Z'),
        'ℬ' => (Style::Script, 'B'),
        'ℰ' => (Style::Script, 'E'),
        'ℱ' => (Style::Script, 'F'),
        'ℋ' => (Style::Script, 'H'),
        'ℐ' => (Style::Script, 'I'),
        'ℒ' => (Style::Script, 'L'),
        'ℳ' => (Style::Script, 'M'),
        'ℛ' => (Style::Script, 'R'),
        'ℯ' => (Style::Script, 'e'),
        'ℊ' => (Style::Script, 'g'),
        'ℴ' => (Style::Script, 'o'),
        'ℭ' => (Style::Fraktur, 'C'),
        'ℌ' => (Style::Fraktur, 'H'),
        'ℑ' => (Style::Fraktur, 'I'),
        'ℜ' => (Style::Fraktur, 'R'),
        'ℨ' => (Style::Fraktur, 'Z'),
        'ℎ' => (Style::Normal, 'h'),
        _ => return None,
    })
}

/// Element text with the space MathML ignores removed.
fn token_text(node: &MathmlNode) -> String {
    let mut text = String::new();
    for word in node
        .text
        .split([' ', '\t', '\n', '\r'])
        .filter(|word| !word.is_empty())
    {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(word);
    }
    text
}

fn width(value: &str) -> i32 {
    let thousandths = match value.trim() {
        "veryverythinmathspace" => 56.0,
        "verythinmathspace" => 111.0,
        "thinmathspace" => 167.0,
        "mediummathspace" => 222.0,
        "thickmathspace" => 278.0,
        "verythickmathspace" => 333.0,
        "veryverythickmathspace" => 389.0,
        value => {
            let split = value
                .find(|character: char| character.is_ascii_alphabetic() || character == '%')
                .unwrap_or(value.len());
            let (number, unit) = value.split_at(split);
            let number: f64 = number.trim().parse().unwrap_or(0.0);
            number
                * match unit {
                    "em" => 1000.0,
                    "ex" => 430.0,
                    "pt" => 100.0,
                    "px" => 80.0,
                    "in" => 7227.0,
                    "cm" => 2845.0,
                    "mm" => 284.5,
                    "pc" => 1200.0,
                    _ => 0.0,
                }
        }
    };
    thousandths.round().clamp(-1e6, 1e6) as i32
}

struct MathmlReader;

impl MathmlReader {
    fn row(&self, nodes: &[MathmlNode], role: Role, depth: usize) -> Result<Vec<Expr>, String> {
        if depth >= MAX_DEPTH {
            return Err("MathML exceeds the nesting limit".into());
        }
        if let [only] = nodes
            && matches!(
                only.name.as_str(),
                "mrow" | "semantics" | "mstyle" | "mpadded"
            )
            && only.attribute("mathvariant").is_none()
        {
            let children = match only.name.as_str() {
                "semantics" => only.children.get(..1).unwrap_or_default(),
                _ => &only.children,
            };
            return self.row(children, role, depth + 1);
        }
        let mut items = Vec::new();
        for node in nodes {
            match node.name.as_str() {
                "mmultiscripts" => {
                    items.extend(self.multiscripts(node, depth)?.into_iter().map(Item::Plain))
                }
                "merror" => {}
                _ => items.push(self.item(node, depth)?),
            }
        }
        let mut stretches = false;
        let alone = items.len() == 1;
        let mut position = 0;
        let mut sequence = self.fences(&items, &mut position, alone, &mut stretches)?;
        while position < items.len() {
            // A closing delimiter without a partner encloses all before it.
            let close = match &items[position] {
                Item::Close(text) => text.clone(),
                _ => String::new(),
            };
            position += 1;
            sequence = vec![Expr::Delimited(String::new(), sequence, close)];
            sequence.extend(self.fences(&items, &mut position, false, &mut stretches)?);
        }
        if stretches && role == Role::Row && !alone {
            sequence = vec![Expr::Delimited(String::new(), sequence, String::new())];
        }
        Ok(sequence)
    }

    /// Collect items up to an unmatched closing delimiter.
    fn fences(
        &self,
        items: &[Item],
        position: &mut usize,
        alone: bool,
        stretches: &mut bool,
    ) -> Result<Vec<Expr>, String> {
        // Open delimiters waiting for a partner, with what follows them.
        let mut stack: Vec<(String, bool, Vec<Expr>)> = Vec::new();
        let mut sequence = Vec::new();
        while let Some(item) = items.get(*position) {
            let innermost = stack.last().map(|(open, bar, _)| (open.clone(), *bar));
            let current = stack
                .last_mut()
                .map_or(&mut sequence, |(_, _, content)| content);
            match item {
                Item::Plain(expression) => current.push(expression.clone()),
                Item::Stretchy(expression) => {
                    *stretches |= innermost.is_none();
                    current.push(expression.clone());
                }
                Item::Open(text) if alone => {
                    current.push(Expr::Symbol(Class::Open, text.clone()));
                }
                Item::Close(text) | Item::Bar(text) if alone => {
                    current.push(Expr::Symbol(Class::Close, text.clone()));
                }
                Item::Open(text)
                    if text == "|" && innermost.as_ref().is_some_and(|(open, _)| open == text) =>
                {
                    current.push(Expr::Symbol(Class::Open, text.clone()));
                }
                Item::Open(text) => stack.push((text.clone(), false, Vec::new())),
                Item::Bar(text) => match innermost {
                    Some((open, true)) if open == *text => {
                        close(&mut stack, &mut sequence, text);
                    }
                    Some((_, false)) => current.push(Expr::Middle(text.clone())),
                    _ => stack.push((text.clone(), true, Vec::new())),
                },
                Item::Close(text) => {
                    if stack.is_empty() {
                        return Ok(sequence);
                    }
                    close(&mut stack, &mut sequence, text);
                }
            }
            *position += 1;
        }
        while !stack.is_empty() {
            close(&mut stack, &mut sequence, "");
        }
        Ok(sequence)
    }

    fn item(&self, node: &MathmlNode, depth: usize) -> Result<Item, String> {
        if node.name != "mo" {
            return self.single(node, depth).map(Item::Plain);
        }
        let text = token_text(node);
        let stretchy = node.attribute("stretchy");
        let mut characters = text.chars();
        if let (Some(character), None) = (characters.next(), characters.next()) {
            if stretchy != Some("false") {
                match character {
                    '(' | '[' | '{' | '⌈' | '⌊' | '⟨' | '〈' | '⟮' => {
                        return Ok(Item::Open(text));
                    }
                    ')' | ']' | '}' | '⌉' | '⌋' | '⟩' | '〉' | '⟯' => {
                        return Ok(Item::Close(text));
                    }
                    '|' | '‖' => {
                        return Ok(match node.attribute("form") {
                            Some("prefix") => Item::Open(text),
                            Some("postfix") => Item::Close(text),
                            _ => Item::Bar(text),
                        });
                    }
                    _ if OPENING.contains(character) => return Ok(Item::Open(text)),
                    _ if CLOSING.contains(character) => return Ok(Item::Close(text)),
                    _ => {}
                }
            }
            if stretchy == Some("true") {
                return Ok(Item::Stretchy(Expr::Symbol(Class::Operator, text)));
            }
            if stretchy.is_none() && STRETCHY.contains(character) {
                return self.single(node, depth).map(Item::Stretchy);
            }
        }
        self.single(node, depth).map(Item::Plain)
    }

    fn argument(&self, node: &MathmlNode, role: Role, depth: usize) -> Result<Expr, String> {
        let sequence = self.row(std::slice::from_ref(node), role, depth + 1)?;
        Ok(group_like(node, sequence))
    }

    fn boxed(
        &self,
        node: Option<&MathmlNode>,
        role: Role,
        depth: usize,
    ) -> Result<Box<Expr>, String> {
        match node {
            Some(node) => self.argument(node, role, depth).map(Box::new),
            None => Err("MathML element lacks a required child".into()),
        }
    }

    fn content(&self, node: &MathmlNode, depth: usize) -> Result<Box<Expr>, String> {
        self.row(&node.children, Role::Row, depth + 1)
            .map(Expr::from_sequence)
            .map(Box::new)
    }

    fn single(&self, node: &MathmlNode, depth: usize) -> Result<Expr, String> {
        if depth >= MAX_DEPTH {
            return Err("MathML exceeds the nesting limit".into());
        }
        let child = |index: usize| node.children.get(index);
        let variant = node.attribute("mathvariant").and_then(style);
        if matches!(node.name.as_str(), "mi" | "mn" | "mo" | "mtext")
            && let Some(width) = lone_space(&token_text(node), node.name == "mtext")
        {
            return Ok(Expr::Space(width));
        }
        Ok(match node.name.as_str() {
            "mi" => identifier(&token_text(node), variant),
            "mn" => {
                let (_, digits) = decode(&token_text(node));
                match variant {
                    Some(Style::Italic) | None => Expr::Number(digits),
                    Some(style) => Expr::Styled(style, vec![Expr::Number(digits)]),
                }
            }
            "mo" => operator(&token_text(node)),
            "mtext" => Expr::Text(variant.unwrap_or(Style::Normal), token_text(node)),
            "ms" => Expr::Text(Style::Normal, format!("“{}”", token_text(node))),
            "mspace" => Expr::Space(node.attribute("width").map_or(0, width)),
            "mrow" | "mpadded" | "mstyle" | "menclose" | "mphantom" | "msqrt" => {
                let content = self.content(node, depth)?;
                match node.name.as_str() {
                    "msqrt" => Expr::Root(None, content),
                    "mphantom" => Expr::Phantom(content),
                    "menclose" => {
                        let notation = node.attribute("notation").unwrap_or_default();
                        let up = notation.contains("updiagonalstrike");
                        let down = notation.contains("downdiagonalstrike");
                        match (up, down) {
                            (true, true) => Expr::Struck(Strike::Cross, content),
                            (true, false) => Expr::Struck(Strike::Up, content),
                            (false, true) => Expr::Struck(Strike::Down, content),
                            _ if notation.split_whitespace().any(|word| word == "box") => {
                                Expr::Boxed(content)
                            }
                            _ => *content,
                        }
                    }
                    _ => {
                        let content = group_like(node, content.sequence().to_vec());
                        match variant {
                            Some(style) => Expr::Styled(style, content.sequence().to_vec()),
                            None => content,
                        }
                    }
                }
            }
            "semantics" | "maction" => match child(0) {
                Some(first) => self.argument(first, Role::Row, depth)?,
                None => Expr::Group(Vec::new()),
            },
            "mfrac" => Expr::Fraction(
                FractionKind::Normal,
                self.boxed(child(0), Role::Row, depth)?,
                self.boxed(child(1), Role::Row, depth)?,
            ),
            "mroot" => Expr::Root(
                Some(self.boxed(child(1), Role::Script, depth)?),
                self.boxed(child(0), Role::Row, depth)?,
            ),
            "msub" | "msup" | "msubsup" => {
                let base = self.boxed(child(0), Role::Script, depth)?;
                let script = |index| self.boxed(child(index), Role::Script, depth);
                let (sub, sup) = match node.name.as_str() {
                    "msub" => (Some(script(1)?), None),
                    "msup" => (None, Some(script(1)?)),
                    _ => (Some(script(1)?), Some(script(2)?)),
                };
                Expr::Script { base, sub, sup }
            }
            "munder" | "mover" | "munderover" => self.stacked(node, depth)?,
            "mmultiscripts" => Expr::Group(self.multiscripts(node, depth)?),
            "mfenced" => {
                let open = node.attribute("open").unwrap_or("(").to_owned();
                let close = node.attribute("close").unwrap_or(")").to_owned();
                let separators: Vec<char> = node
                    .attribute("separators")
                    .unwrap_or(",")
                    .chars()
                    .filter(|character| !character.is_whitespace())
                    .collect();
                let mut content = Vec::new();
                for (index, child) in node.children.iter().enumerate() {
                    if index > 0
                        && let Some(separator) =
                            separators.get(index - 1).or_else(|| separators.last())
                    {
                        content.push(Expr::Symbol(Class::Punctuation, separator.to_string()));
                    }
                    content.push(self.argument(child, Role::Row, depth)?);
                }
                let content = match content.as_slice() {
                    [_] => content,
                    _ => vec![Expr::Group(content)],
                };
                Expr::Delimited(open, content, close)
            }
            "mtable" => self.table(node, depth)?,
            "maligngroup" | "malignmark" | "merror" => Expr::Group(Vec::new()),
            name => return Err(format!("unexpected MathML element {name}")),
        })
    }

    fn stacked(&self, node: &MathmlNode, depth: usize) -> Result<Expr, String> {
        let above = node.name == "mover";
        let base = self.boxed(node.children.first(), Role::Script, depth)?;
        let script = |index: usize| self.boxed(node.children.get(index), Role::Script, depth);
        if node.name != "munderover" {
            let script = script(1)?;
            if let Expr::Symbol(_, mark) = script.as_ref()
                && accent_command(mark, above).is_some()
            {
                return Ok(Expr::Accent {
                    above,
                    mark: mark.clone(),
                    base,
                });
            }
            let (under, over) = if above {
                (None, Some(script))
            } else {
                (Some(script), None)
            };
            return Ok(Expr::Stacked {
                limits: Limits::Fixed,
                base,
                under,
                over,
            });
        }
        Ok(Expr::Stacked {
            limits: Limits::Fixed,
            base,
            under: Some(script(1)?),
            over: Some(script(2)?),
        })
    }

    fn multiscripts(&self, node: &MathmlNode, depth: usize) -> Result<Vec<Expr>, String> {
        let Some((base, scripts)) = node.children.split_first() else {
            return Err("MathML element lacks a required child".into());
        };
        let divide = scripts
            .iter()
            .position(|script| script.name == "mprescripts")
            .unwrap_or(scripts.len());
        let attach = |mut expression: Expr, scripts: &[MathmlNode]| -> Result<Expr, String> {
            for pair in scripts.chunks(2) {
                expression = Expr::Script {
                    base: Box::new(expression),
                    sub: Some(self.boxed(pair.first(), Role::Script, depth)?),
                    sup: Some(self.boxed(pair.get(1), Role::Script, depth)?),
                };
            }
            Ok(expression)
        };
        let before = attach(
            Expr::Group(Vec::new()),
            scripts.get(divide + 1..).unwrap_or_default(),
        )?;
        let after = attach(self.argument(base, Role::Row, depth)?, &scripts[..divide])?;
        Ok(vec![before, after])
    }

    fn table(&self, node: &MathmlNode, depth: usize) -> Result<Expr, String> {
        let mut rows = Vec::new();
        let mut columns: Vec<ColumnAlignment> = Vec::new();
        for row in &node.children {
            let cells = match row.name.as_str() {
                "mtr" => row.children.as_slice(),
                // The first cell of a labelled row is its label.
                "mlabeledtr" => row.children.get(1..).unwrap_or_default(),
                _ => continue,
            };
            let mut contents = Vec::new();
            for (index, cell) in cells.iter().enumerate() {
                let alignment = cell
                    .attribute("columnalign")
                    .or_else(|| row.attribute("columnalign"))
                    .map(str::trim);
                let alignment = match alignment {
                    Some("left") => ColumnAlignment::Left,
                    Some("right") => ColumnAlignment::Right,
                    _ => ColumnAlignment::Center,
                };
                if index == columns.len() {
                    columns.push(alignment);
                }
                let sequence = self.row(&cell.children, Role::Row, depth + 1)?;
                contents.push(match sequence.len() {
                    0 => sequence,
                    _ => vec![Expr::from_sequence(sequence)],
                });
            }
            rows.push(contents);
        }
        for row in &mut rows {
            row.resize(columns.len(), Vec::new());
        }
        Ok(Expr::Array(Array {
            columns,
            aligned: false,
            rows,
        }))
    }
}

fn close(stack: &mut Vec<(String, bool, Vec<Expr>)>, outer: &mut Vec<Expr>, end: &str) {
    if let Some((open, _, content)) = stack.pop() {
        let delimited = Expr::Delimited(open, content, end.to_owned());
        stack
            .last_mut()
            .map_or(outer, |(_, _, content)| content)
            .push(delimited);
    }
}

/// Keep an `mrow` of several elements visible as a group.
fn group_like(node: &MathmlNode, sequence: Vec<Expr>) -> Expr {
    let visible = node.name == "mrow" && node.children.len() > 1;
    if visible && !matches!(sequence.as_slice(), [Expr::Delimited(..)]) {
        Expr::Group(sequence)
    } else {
        Expr::from_sequence(sequence)
    }
}

pub(super) fn accent_command(mark: &str, above: bool) -> Option<&'static str> {
    let accents = if above { ACCENTS_ABOVE } else { ACCENTS_BELOW };
    let mut characters = mark.chars();
    match (characters.next(), characters.next()) {
        (Some(character), None) => accents
            .iter()
            .find_map(|(accent, command)| (*accent == character).then_some(*command)),
        _ => None,
    }
}

fn operator(text: &str) -> Expr {
    let mut characters = text.chars();
    match (characters.next(), characters.next()) {
        (None, _) => Expr::Function(String::new()),
        (Some('\u{2061}'..='\u{2064}'), None) => Expr::Symbol(Class::Ordinary, String::new()),
        (Some(character), None) if SPACED.contains(character) => {
            Expr::Symbol(Class::Relation, text.to_owned())
        }
        (Some(_), None) => Expr::Symbol(Class::Operator, text.to_owned()),
        _ if LONG_OPERATORS.contains(&text) => Expr::Symbol(Class::Operator, text.to_owned()),
        _ => Expr::Function(text.to_owned()),
    }
}

/// The operators of several characters that are no names.
const LONG_OPERATORS: &[&str] = &[
    "!!",
    "!=",
    "&&",
    "**",
    "*=",
    "++",
    "+=",
    "--",
    "-=",
    "->",
    "..",
    "...",
    "//",
    "/=",
    ":=",
    "<=",
    "<>",
    "==",
    ">=",
    "||",
    "|||",
    "∽\u{331}",
    "≂\u{338}",
    "≎\u{338}",
    "≏\u{338}",
    "≦\u{338}",
    "≪\u{338}",
    "≫\u{338}",
    "≿\u{338}",
    "⊂\u{20d2}",
    "⊃\u{20d2}",
    "⊏\u{338}",
    "⊐\u{338}",
    "⧏\u{338}",
    "⧐\u{338}",
    "⩽\u{338}",
    "⩾\u{338}",
    "⪡\u{338}",
    "⪢\u{338}",
    "⪯\u{338}",
    "⪰\u{338}",
    "⫝\u{338}",
];

/// The width of a token that is no more than one space. Only in text is every
/// space a width.
fn lone_space(text: &str, is_text: bool) -> Option<i32> {
    Some(match text {
        "\u{2001}" | "\u{2003}" => 1000,
        "\u{2009}" => 167,
        _ if !is_text => return None,
        "\u{2002}" => 500,
        "\u{2004}" | "\u{2007}" => 333,
        "\u{2005}" | "\u{205f}" | "\u{a0}" => 222,
        "\u{2006}" | "\u{202f}" => 167,
        "\u{200a}" => 111,
        "\u{200b}" => 0,
        _ => return None,
    })
}

/// Plain letters and digits behind styled ones, with the last style seen.
fn decode(text: &str) -> (Option<Style>, String) {
    let mut style = None;
    let mut plain = String::new();
    for character in text.chars() {
        match plain_letter(character) {
            Some((found, letter)) => {
                style = Some(found);
                plain.push(letter);
            }
            None => plain.push(character),
        }
    }
    (style, plain)
}

pub(super) fn identifier(text: &str, variant: Option<Style>) -> Expr {
    if is_function(text) {
        return Expr::Function(text.to_owned());
    }
    let (found, plain) = decode(text);
    let Some(style) = variant else {
        return match found {
            // Letters Unicode kept outside the alphabets have TeX names.
            Some(_) if text.chars().all(|character| (character as u32) < 0x1d400) => {
                Expr::Identifier(text.to_owned())
            }
            Some(Style::Normal) | None => Expr::Identifier(plain),
            Some(style) => Expr::Styled(style, vec![Expr::Identifier(plain)]),
        };
    };
    Expr::Styled(style, vec![Expr::Identifier(plain)])
}
