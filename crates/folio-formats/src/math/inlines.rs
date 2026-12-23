//! TeX formulas as ordinary inlines, for formats without formula markup.
//!
//! Handles what a line of text can show: letters, numbers, symbols, scripts,
//! accents and alphabets. Fractions, roots, stacked limits and matrices are
//! left to the caller, which keeps the TeX source.

use super::symbols;
use folio_core::model::{Attr, Inline};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Class {
    Letter,
    Ordinary,
    Binary,
    Relation,
    Punctuation,
    Open,
    Close,
    /// Operators whose limits go above and below.
    Limits,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Alphabet {
    Upright,
    Italic,
    Bold,
    BoldItalic,
    Monospace,
    DoubleStruck,
    Script,
    Fraktur,
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Number(String),
    Symbol(String, Class),
    Text(Vec<Inline>),
    Function {
        name: String,
        limits: bool,
    },
    Space(String),
    Group(Vec<Node>),
    Styled(Alphabet, Vec<Node>),
    Scripts {
        base: Option<Box<Node>>,
        subscript: Option<Box<Node>>,
        primes: Option<String>,
        superscript: Option<Box<Node>>,
    },
}

const THIN_SPACE: &str = "\u{2006}";
const MAX_NESTING: usize = 64;

/// The formula as inlines, or `None` when it needs more than running text.
pub(crate) fn tex_to_inlines(source: &str) -> Option<Vec<Inline>> {
    let mut parser = Parser {
        source: source.chars().collect(),
        at: 0,
        depth: 0,
        unclosed: HashSet::new(),
    };
    let nodes = parser.sequence(End::Input)?;
    let mut out = Vec::new();
    render(&nodes, None, &mut out)?;
    Some(out)
}

#[derive(Clone, Copy, PartialEq)]
enum End<'a> {
    Input,
    Brace,
    Right,
    Environment(&'a str),
}

struct Parser {
    source: Vec<char>,
    at: usize,
    depth: usize,
    /// Positions after a `\\left` delimiter that has no matching `\\right`.
    unclosed: HashSet<usize>,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.source.get(self.at).copied()
    }

    fn take(&mut self, expected: char) -> bool {
        let found = self.peek() == Some(expected);
        self.at += usize::from(found);
        found
    }

    fn take_while(&mut self, accept: impl Fn(char) -> bool) -> String {
        let start = self.at;
        while self.peek().is_some_and(&accept) {
            self.at += 1;
        }
        self.source[start..self.at].iter().collect()
    }

    fn skip_blank(&mut self) {
        loop {
            self.take_while(char::is_whitespace);
            if !self.take('%') {
                return;
            }
            self.take_while(|character| character != '\n');
        }
    }

    /// The name after a backslash at the current position.
    fn command_name(&mut self) -> Option<String> {
        if !self.take('\\') {
            return None;
        }
        let name = self.take_while(|character| character.is_ascii_alphabetic());
        if !name.is_empty() {
            return Some(name);
        }
        let symbol = self.peek()?;
        self.at += 1;
        Some(symbol.to_string())
    }

    fn at_command(&mut self, name: &str) -> bool {
        let start = self.at;
        let found = self.command_name().as_deref() == Some(name);
        if !found {
            self.at = start;
        }
        found
    }

    fn sequence(&mut self, end: End<'_>) -> Option<Vec<Node>> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return None;
        }
        let mut nodes = Vec::new();
        loop {
            self.skip_blank();
            let finished = match end {
                End::Input => self.peek().is_none(),
                End::Brace => self.take('}'),
                End::Right => self.at_command("right"),
                End::Environment(name) => {
                    self.at_command("end") && {
                        if self.braced_source()? != name {
                            return None;
                        }
                        true
                    }
                }
            };
            if finished {
                self.depth -= 1;
                return Some(nodes);
            }
            let base = if matches!(self.peek()?, '_' | '^') {
                None
            } else {
                match self.atom()? {
                    Some(node) => Some(node),
                    None => continue,
                }
            };
            nodes.push(self.scripts(base)?);
        }
    }

    fn scripts(&mut self, base: Option<Node>) -> Option<Node> {
        let mut subscript = None;
        let mut superscript = None;
        let mut primes = 0;
        loop {
            self.skip_blank();
            match self.peek() {
                Some('_') if subscript.is_none() => {
                    self.at += 1;
                    subscript = Some(Box::new(self.argument()?));
                }
                Some('^') if superscript.is_none() => {
                    self.at += 1;
                    superscript = Some(Box::new(self.argument()?));
                }
                Some('\'') if superscript.is_none() => {
                    self.at += 1;
                    primes += 1;
                }
                _ => break,
            }
        }
        if subscript.is_none() && superscript.is_none() && primes == 0 {
            return base;
        }
        Some(Node::Scripts {
            base: base.map(Box::new),
            subscript,
            primes: (primes > 0).then(|| match primes {
                1 => "\u{2032}".to_owned(),
                2 => "\u{2033}".to_owned(),
                3 => "\u{2034}".to_owned(),
                4 => "\u{2057}".to_owned(),
                count => "\u{2032}".repeat(count),
            }),
            superscript,
        })
    }

    /// One token or braced group, as taken by commands and scripts.
    fn argument(&mut self) -> Option<Node> {
        self.skip_blank();
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return None;
        }
        let node = match self.peek()? {
            digit if digit.is_ascii_digit() => {
                self.at += 1;
                Node::Number(digit.to_string())
            }
            '\'' => {
                self.at += 1;
                Node::Symbol("\u{2032}".to_owned(), Class::Ordinary)
            }
            _ => self.atom()??,
        };
        self.depth -= 1;
        Some(node)
    }

    fn braced_source(&mut self) -> Option<String> {
        self.skip_blank();
        if !self.take('{') {
            return None;
        }
        let text = self.take_while(|character| !matches!(character, '{' | '}'));
        self.take('}').then_some(text)
    }

    /// `Some(None)` is something that leaves no trace in the text.
    fn atom(&mut self) -> Option<Option<Node>> {
        let character = self.peek()?;
        if character == '\\' {
            return self.command();
        }
        self.at += 1;
        let symbol = |text: &str| Node::Symbol(text.to_owned(), symbols::character(character));
        Some(Some(match character {
            '{' => group(self.sequence(End::Brace)?),
            '0'..='9' => {
                self.at -= 1;
                let mut number = self.take_while(|digit| digit.is_ascii_digit());
                if self.peek() == Some('.')
                    && self
                        .source
                        .get(self.at + 1)
                        .is_some_and(char::is_ascii_digit)
                {
                    self.at += 1;
                    number.push('.');
                    number.push_str(&self.take_while(|digit| digit.is_ascii_digit()));
                }
                Node::Number(number)
            }
            '~' => Node::Space("\u{a0}".to_owned()),
            '-' => Node::Symbol("\u{2212}".to_owned(), Class::Binary),
            '`' => symbol("\u{2018}"),
            '\'' => symbol("\u{2032}"),
            '}' | '$' | '&' | '#' | '"' | '_' | '^' => return None,
            character => symbol(character.encode_utf8(&mut [0; 4])),
        }))
    }

    fn command(&mut self) -> Option<Option<Node>> {
        let name = self.command_name()?;
        let space = |text: &str| Some(Some(Node::Space(text.to_owned())));
        let alphabet = match name.as_str() {
            "mathrm" | "mathup" | "mathsf" => Some(Alphabet::Upright),
            "mathit" => Some(Alphabet::Italic),
            "mathbf" | "boldsymbol" | "bm" | "pmb" | "symbf" => Some(Alphabet::Bold),
            "mathbfit" => Some(Alphabet::BoldItalic),
            "mathtt" => Some(Alphabet::Monospace),
            "mathbb" => Some(Alphabet::DoubleStruck),
            "mathcal" | "mathscr" => Some(Alphabet::Script),
            "mathfrak" => Some(Alphabet::Fraktur),
            _ => None,
        };
        if let Some(alphabet) = alphabet {
            return Some(Some(Node::Styled(
                alphabet,
                group_content(self.argument()?),
            )));
        }
        if let Some(mark) = accent(&name) {
            let Node::Symbol(letter, Class::Letter) = self.argument()? else {
                return None;
            };
            return Some(Some(Node::Symbol(format!("{letter}{mark}"), Class::Letter)));
        }
        if is_function(&name) {
            let limits = has_limits(&name);
            return Some(Some(Node::Function { name, limits }));
        }
        match name.as_str() {
            "," | "thinspace" => space(THIN_SPACE),
            ":" | ">" | " " => space("\u{a0}"),
            ";" => space("\u{2005}"),
            "!" | "negthinspace" => space("\u{200a}"),
            "quad" => space("\u{200a}\u{2001}"),
            "qquad" => space("\u{200a}\u{2001}\u{2001}"),
            "hspace" | "mspace" => {
                let ems = match (name.as_str(), self.braced_source()?.as_str()) {
                    ("mspace", "18mu") => 1,
                    ("hspace", width) => width.strip_suffix("em")?.parse().ok()?,
                    _ => return None,
                };
                if !(1..=8).contains(&ems) {
                    return None;
                }
                space(&format!("\u{200a}{}", "\u{2001}".repeat(ems)))
            }
            "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" | "nonumber"
            | "allowbreak" => Some(None),
            "label" | "tag" | "color" => {
                self.braced_source()?;
                Some(None)
            }
            "text" | "mbox" | "textrm" | "textsf" => {
                Some(Some(Node::Text(self.text_argument()?)))
            }
            "textbf" => Some(Some(Node::Text(vec![Inline::Strong(
                self.text_argument()?,
            )]))),
            "textit" => Some(Some(Node::Text(vec![Inline::Emph(self.text_argument()?)]))),
            "texttt" => {
                let text = crate::wiki::stringify(&self.text_argument()?);
                Some(Some(Node::Text(vec![Inline::Code(Attr::empty(), text)])))
            }
            "ensuremath" => Some(Some(self.argument()?)),
            "operatorname" | "mathop" => {
                let limits = self.take('*');
                let name = self.braced_source()?.replace("\\,", THIN_SPACE);
                let plain = |character: char| {
                    character.is_alphanumeric()
                        || matches!(character, '-' | ' ' | '\u{2006}')
                };
                if name.is_empty() || !name.chars().all(plain) {
                    return None;
                }
                Some(Some(Node::Function {
                    name: name.replace(' ', ""),
                    limits,
                }))
            }
            "mathbin" | "mathrel" | "mathord" | "mathopen" | "mathclose" | "mathpunct" => {
                let (Node::Symbol(text, _) | Node::Number(text)) = self.argument()? else {
                    return None;
                };
                let class = match name.as_str() {
                    "mathbin" => Class::Binary,
                    "mathrel" => Class::Relation,
                    "mathopen" => Class::Open,
                    "mathclose" => Class::Close,
                    "mathpunct" => Class::Punctuation,
                    _ => Class::Ordinary,
                };
                Some(Some(Node::Symbol(text, class)))
            }
            "bmod" => Some(Some(Node::Text(vec![Inline::Str(
                "\u{a0}mod\u{2006}\u{a0}".to_owned(),
            )]))),
            "pmod" => {
                let modulus = self.argument()?;
                Some(Some(Node::Group(vec![
                    Node::Text(vec![Inline::Str("\u{a0}(mod\u{2006}\u{a0}".to_owned())]),
                    modulus,
                    Node::Symbol(")".to_owned(), Class::Close),
                ])))
            }
            "not" => {
                self.skip_blank();
                let negated = match self.atom()?? {
                    Node::Symbol(text, Class::Letter) => {
                        Node::Symbol(format!("{text}\u{338}"), Class::Letter)
                    }
                    Node::Number(text) => Node::Number(format!("{text}\u{338}")),
                    Node::Symbol(text, Class::Relation) => {
                        Node::Symbol(negated(&text)?.to_owned(), Class::Relation)
                    }
                    _ => return None,
                };
                Some(Some(negated))
            }
            "left" => self.delimited().map(Some),
            "big" | "Big" | "bigg" | "Bigg" | "bigl" | "Bigl" | "biggl" | "Biggl" | "bigr"
            | "Bigr" | "biggr" | "Biggr" => {
                self.skip_blank();
                let node = if self.take('/') {
                    Node::Symbol("/".to_owned(), Class::Ordinary)
                } else {
                    self.delimiter()??
                };
                Some(Some(node))
            }
            "begin" => {
                let environment = self.braced_source()?;
                if !matches!(environment.as_str(), "equation" | "equation*") {
                    return None;
                }
                let nodes = self.sequence(End::Environment(&environment))?;
                Some(Some(group(nodes)))
            }
            name => {
                let (text, class) = symbols::command(name)?;
                let _nolimits = self.at_command("nolimits");
                Some(Some(Node::Symbol(text.to_owned(), class)))
            }
        }
    }

    /// `Some(None)` is the empty delimiter `.`.
    fn delimiter(&mut self) -> Option<Option<Node>> {
        self.skip_blank();
        let node = match self.peek()? {
            '.' => {
                self.at += 1;
                return Some(None);
            }
            '<' => {
                self.at += 1;
                Node::Symbol("\u{27e8}".to_owned(), Class::Open)
            }
            '>' => {
                self.at += 1;
                Node::Symbol("\u{27e9}".to_owned(), Class::Close)
            }
            '\\' => {
                let name = self.command_name()?;
                let (text, class) = symbols::command(&name)?;
                Node::Symbol(text.to_owned(), class)
            }
            _ => self.atom()??,
        };
        matches!(node, Node::Symbol(_, Class::Open | Class::Close)).then_some(Some(node))
    }

    fn delimited(&mut self) -> Option<Node> {
        let mut nodes: Vec<_> = self.delimiter()?.into_iter().collect();
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return None;
        }
        let content = self.at;
        if self.unclosed.contains(&content) {
            self.depth -= 1;
            return nodes.pop();
        }
        loop {
            self.skip_blank();
            if self.peek().is_none() {
                // Without `\right` the opening delimiter is an ordinary symbol.
                self.at = content;
                self.unclosed.insert(content);
                self.depth -= 1;
                return nodes.pop();
            }
            if self.at_command("middle") {
                nodes.extend(self.delimiter()?);
                continue;
            }
            let start = self.at;
            if self.at_command("right") {
                nodes.extend(self.delimiter()?);
                self.depth -= 1;
                return Some(Node::Group(nodes));
            }
            self.at = start;
            let base = if matches!(self.peek()?, '_' | '^') {
                None
            } else {
                match self.atom()? {
                    Some(node) => Some(node),
                    None => continue,
                }
            };
            nodes.push(self.scripts(base)?);
        }
    }

    fn text_argument(&mut self) -> Option<Vec<Inline>> {
        self.skip_blank();
        if !self.take('{') {
            let character = self.peek()?;
            self.at += 1;
            return character
                .is_alphanumeric()
                .then(|| vec![Inline::Str(character.to_string())]);
        }
        let mut out = Vec::new();
        let mut text = String::new();
        loop {
            let character = self.peek()?;
            self.at += 1;
            match character {
                '}' => {
                    push_text(&mut out, &mut text);
                    return Some(out);
                }
                '$' => {
                    push_text(&mut out, &mut text);
                    let formula = self.take_while(|character| character != '$');
                    if !self.take('$') {
                        return None;
                    }
                    out.extend(tex_to_inlines(&formula)?);
                }
                '\\' => {
                    let escaped = self.peek()?;
                    self.at += 1;
                    match escaped {
                        '_' | '&' | '%' | '$' | '#' | '{' | '}' => text.push(escaped),
                        ' ' => text.push('\u{a0}'),
                        _ => return None,
                    }
                }
                '{' => return None,
                '~' => text.push('\u{a0}'),
                character if character.is_whitespace() => {
                    if !text.ends_with(' ') {
                        text.push(' ');
                    }
                }
                character => text.push(character),
            }
        }
    }
}

fn push_text(out: &mut Vec<Inline>, text: &mut String) {
    if !text.is_empty() {
        let smart = std::mem::take(text)
            .replace("---", "\u{2014}")
            .replace("--", "\u{2013}")
            .replace("``", "\u{201c}")
            .replace("''", "\u{201d}")
            .replace('`', "\u{2018}")
            .replace('\'', "\u{2019}");
        out.push(Inline::Str(smart));
    }
}

/// A group of one thing is that thing.
fn group(mut nodes: Vec<Node>) -> Node {
    if nodes.len() == 1 {
        nodes.remove(0)
    } else {
        Node::Group(nodes)
    }
}

fn group_content(node: Node) -> Vec<Node> {
    match node {
        Node::Group(nodes) => nodes,
        node => vec![node],
    }
}

fn accent(name: &str) -> Option<char> {
    Some(match name {
        "acute" => '\u{301}',
        "bar" => '\u{304}',
        "breve" => '\u{306}',
        "check" => '\u{30c}',
        "dot" => '\u{307}',
        "grave" => '\u{300}',
        "hat" | "widehat" => '\u{302}',
        "mathring" => '\u{30a}',
        "overrightarrow" | "vec" => '\u{20d7}',
        "tilde" | "widetilde" => '\u{303}',
        _ => return None,
    })
}

fn is_function(name: &str) -> bool {
    has_limits(name)
        || matches!(
            name,
            "sin"
                | "cos"
                | "tan"
                | "cot"
                | "sec"
                | "csc"
                | "arcsin"
                | "arccos"
                | "arctan"
                | "sinh"
                | "cosh"
                | "tanh"
                | "coth"
                | "log"
                | "ln"
                | "lg"
                | "exp"
                | "dim"
                | "ker"
                | "hom"
                | "arg"
                | "deg"
        )
}

fn has_limits(name: &str) -> bool {
    matches!(
        name,
        "lim" | "limsup" | "liminf" | "max" | "min" | "sup" | "inf" | "det" | "gcd" | "Pr"
    )
}

fn negated(relation: &str) -> Option<&'static str> {
    Some(match relation {
        "=" => "\u{2260}",
        "<" => "\u{226e}",
        ">" => "\u{226f}",
        "\u{2208}" => "\u{2209}",
        "\u{220b}" => "\u{220c}",
        "\u{223c}" => "\u{2241}",
        "\u{2245}" => "\u{2246}",
        "\u{2248}" => "\u{2249}",
        "\u{2261}" => "\u{2262}",
        "\u{2264}" => "\u{2270}",
        "\u{2265}" => "\u{2271}",
        "\u{227a}" => "\u{2280}",
        "\u{227b}" => "\u{2281}",
        "\u{2282}" => "\u{2284}",
        "\u{2283}" => "\u{2285}",
        "\u{2286}" => "\u{2288}",
        "\u{2287}" => "\u{2289}",
        "\u{22a2}" => "\u{22ac}",
        "\u{2225}" => "\u{2226}",
        "\u{2192}" => "\u{219b}",
        "\u{2190}" => "\u{219a}",
        _ => return None,
    })
}

fn render(nodes: &[Node], alphabet: Option<Alphabet>, out: &mut Vec<Inline>) -> Option<()> {
    for (index, node) in nodes.iter().enumerate() {
        let previous = index.checked_sub(1).map(|index| &nodes[index]);
        let next = nodes.get(index + 1);
        let class = |node: &Node| match node {
            Node::Symbol(_, class) => Some(*class),
            _ => None,
        };
        let before_space = next.is_none_or(|next| matches!(next, Node::Space(_)));
        let next = next.and_then(class);
        let spaces = match node {
            Node::Symbol(_, Class::Binary)
                if previous.is_some_and(|previous| {
                    !matches!(
                        class(previous),
                        Some(
                            Class::Binary
                                | Class::Relation
                                | Class::Open
                                | Class::Punctuation
                                | Class::Limits
                        )
                    )
                }) && !before_space
                    && !matches!(
                        next,
                        Some(Class::Relation | Class::Close | Class::Punctuation)
                    ) =>
            {
                ("\u{2005}", "\u{2005}")
            }
            Node::Symbol(_, Class::Relation) if !before_space => ("\u{2004}", "\u{2004}"),
            Node::Symbol(_, Class::Punctuation)
                if !before_space
                    && next != Some(Class::Punctuation)
                    && previous.and_then(class) != Some(Class::Open) =>
            {
                ("", THIN_SPACE)
            }
            _ => ("", ""),
        };
        push_str(out, spaces.0);
        render_node(node, alphabet, out)?;
        push_str(out, spaces.1);
    }
    Some(())
}

fn push_str(out: &mut Vec<Inline>, text: &str) {
    if !text.is_empty() {
        out.push(Inline::Str(text.to_owned()));
    }
}

fn render_node(node: &Node, alphabet: Option<Alphabet>, out: &mut Vec<Inline>) -> Option<()> {
    match node {
        Node::Number(text) => out.push(leaf(text, alphabet, false)),
        Node::Symbol(text, class) => out.push(leaf(text, alphabet, *class == Class::Letter)),
        Node::Text(inlines) => out.extend_from_slice(inlines),
        Node::Function { name, .. } => {
            out.push(leaf(name, alphabet, false));
            push_str(out, THIN_SPACE);
        }
        Node::Space(text) => push_str(out, text),
        Node::Group(nodes) => render(nodes, alphabet, out)?,
        Node::Styled(alphabet, nodes) => render(nodes, Some(*alphabet), out)?,
        Node::Scripts {
            base,
            subscript,
            primes,
            superscript,
        } => {
            match base.as_deref() {
                Some(Node::Function { limits: true, .. } | Node::Symbol(_, Class::Limits))
                    if subscript.is_some() && superscript.is_some() =>
                {
                    return None;
                }
                Some(Node::Function { name, .. }) => out.push(leaf(name, alphabet, false)),
                Some(base) => render_node(base, alphabet, out)?,
                None => {}
            }
            if let Some(subscript) = subscript {
                out.push(Inline::Subscript(script(subscript, alphabet)?));
            }
            if let Some(primes) = primes {
                out.push(Inline::Superscript(vec![leaf(primes, alphabet, false)]));
            }
            if let Some(superscript) = superscript {
                out.push(Inline::Superscript(script(superscript, alphabet)?));
            }
        }
    }
    Some(())
}

fn script(node: &Node, alphabet: Option<Alphabet>) -> Option<Vec<Inline>> {
    let mut out = Vec::new();
    match node {
        Node::Function { name, .. } => out.push(leaf(name, alphabet, false)),
        Node::Group(nodes) => render(nodes, alphabet, &mut out)?,
        node => render_node(node, alphabet, &mut out)?,
    }
    Some(out)
}

fn leaf(text: &str, alphabet: Option<Alphabet>, letter: bool) -> Inline {
    let plain = Inline::Str(text.to_owned());
    match alphabet {
        None if letter => Inline::Emph(vec![plain]),
        None | Some(Alphabet::Upright) => plain,
        Some(Alphabet::Italic) => Inline::Emph(vec![plain]),
        Some(Alphabet::Bold) => Inline::Strong(vec![plain]),
        Some(Alphabet::BoldItalic) => Inline::Strong(vec![Inline::Emph(vec![plain])]),
        Some(Alphabet::Monospace) => Inline::Code(Attr::empty(), text.to_owned()),
        Some(alphabet) => Inline::Str(
            text.chars()
                .map(|character| mathematical(character, alphabet).unwrap_or(character))
                .collect(),
        ),
    }
}

/// The Unicode mathematical letter or digit. Letters that existed before the
/// mathematical block keep their older code points.
fn mathematical(character: char, alphabet: Alphabet) -> Option<char> {
    let older = match (alphabet, character) {
        (Alphabet::DoubleStruck, 'C') => '\u{2102}',
        (Alphabet::DoubleStruck, 'H') => '\u{210d}',
        (Alphabet::DoubleStruck, 'N') => '\u{2115}',
        (Alphabet::DoubleStruck, 'P') => '\u{2119}',
        (Alphabet::DoubleStruck, 'Q') => '\u{211a}',
        (Alphabet::DoubleStruck, 'R') => '\u{211d}',
        (Alphabet::DoubleStruck, 'Z') => '\u{2124}',
        (Alphabet::Script, 'B') => '\u{212c}',
        (Alphabet::Script, 'E') => '\u{2130}',
        (Alphabet::Script, 'F') => '\u{2131}',
        (Alphabet::Script, 'H') => '\u{210b}',
        (Alphabet::Script, 'I') => '\u{2110}',
        (Alphabet::Script, 'L') => '\u{2112}',
        (Alphabet::Script, 'M') => '\u{2133}',
        (Alphabet::Script, 'R') => '\u{211b}',
        (Alphabet::Script, 'e') => '\u{212f}',
        (Alphabet::Script, 'g') => '\u{210a}',
        (Alphabet::Script, 'o') => '\u{2134}',
        (Alphabet::Fraktur, 'C') => '\u{212d}',
        (Alphabet::Fraktur, 'H') => '\u{210c}',
        (Alphabet::Fraktur, 'I') => '\u{2111}',
        (Alphabet::Fraktur, 'R') => '\u{211c}',
        (Alphabet::Fraktur, 'Z') => '\u{2128}',
        _ => '\0',
    };
    if older != '\0' {
        return Some(older);
    }
    let (upper, lower) = match alphabet {
        Alphabet::DoubleStruck => (0x1d538, 0x1d552),
        Alphabet::Script => (0x1d49c, 0x1d4b6),
        Alphabet::Fraktur => (0x1d504, 0x1d51e),
        _ => return None,
    };
    let code = u32::from(character);
    char::from_u32(match character {
        'A'..='Z' => upper + code - u32::from('A'),
        'a'..='z' => lower + code - u32::from('a'),
        '0'..='9' if alphabet == Alphabet::DoubleStruck => 0x1d7d8 + code - u32::from('0'),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(source: &str) -> Option<String> {
        fn write(inlines: &[Inline], out: &mut String) {
            for inline in inlines {
                let (mark, children) = match inline {
                    Inline::Str(text) => {
                        out.push_str(text);
                        continue;
                    }
                    Inline::Emph(children) => ('/', children),
                    Inline::Strong(children) => ('*', children),
                    Inline::Superscript(children) => ('^', children),
                    Inline::Subscript(children) => ('_', children),
                    other => panic!("unexpected {other:?}"),
                };
                out.push(mark);
                write(children, out);
                out.push(mark);
            }
        }
        let mut out = String::new();
        write(&tex_to_inlines(source)?, &mut out);
        Some(out)
    }

    #[test]
    fn spacing_follows_symbol_classes() {
        for (source, expected) in [
            ("x+-1", "/x/\u{2005}+\u{2005}\u{2212}1"),
            ("(-a)", "(\u{2212}/a/)"),
            ("a=", "/a/="),
            ("x_1'^2", "/x/_1_^\u{2032}^^2^"),
            ("f(a,b)", "/f/(/a/,\u{2006}/b/)"),
            ("\\sin x", "sin\u{2006}/x/"),
            ("\\mathbf{v}\\in\\mathbb{R}^3", "*v*\u{2004}\u{2208}\u{2004}\u{211d}^3^"),
            ("\\int_0^1 f", "\u{222b}_0_^1^/f/"),
            ("\\left(a\\right)+b", "(/a/)\u{2005}+\u{2005}/b/"),
        ] {
            assert_eq!(flat(source).as_deref(), Some(expected), "{source}");
        }
    }

    #[test]
    fn stacked_and_broken_formulas_are_refused() {
        for source in [
            "\\frac{a}{b}",
            "\\sqrt x",
            "\\sum_{i=0}^n i",
            "{a",
            "a}",
            "\\nonsense",
            "a&b",
            "\\hat{ab}",
            "\\left",
            "x^",
        ] {
            assert_eq!(tex_to_inlines(source), None, "{source}");
        }
        assert_eq!(tex_to_inlines(&"{".repeat(100_000)), None);
        assert_eq!(tex_to_inlines(&"\\left(".repeat(5_000)), None);
        assert!(tex_to_inlines(&"\\left(".repeat(40)).is_some());
        assert_eq!(tex_to_inlines(&"x^".repeat(100_000)), None);
    }
}
