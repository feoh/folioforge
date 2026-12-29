//! StarMath, the formula language of OpenDocument editors.
use super::{
    Array, Class, ColumnAlignment, Expr, FractionKind, Limits, Strike, Style, mathml::restyle,
    tex_writer,
};

/// Whether movable limits are drawn above and below or beside the base.
#[derive(Clone, Copy)]
pub(super) struct StarMath {
    pub display: bool,
}

/// Names for symbols, and whether the name is set apart from what precedes it.
const SYMBOLS: &[(&str, &str, bool)] = &[
    ("α", "%ialpha", false),
    ("β", "%ibeta", false),
    ("γ", "%igamma", false),
    ("δ", "%idelta", false),
    ("ϵ", "%iepsilon", false),
    ("ε", "%ivarepsilon", false),
    ("ζ", "%izeta", false),
    ("η", "%ieta", false),
    ("θ", "%itheta", false),
    ("ϑ", "%ivartheta", false),
    ("ι", "%iiota", false),
    ("κ", "%ikappa", false),
    ("λ", "%ilambda", false),
    ("μ", "%imu", false),
    ("ν", "%inu", false),
    ("ξ", "%ixi", false),
    ("ο", "%iomicron", false),
    ("π", "%ipi", false),
    ("ϖ", "%ivarpi", false),
    ("ρ", "%irho", false),
    ("𝜚", "%ivarrho", false),
    ("σ", "%isigma", false),
    ("𝜍", "%ivarsigma", false),
    ("τ", "%itau", false),
    ("υ", "%iupsilon", false),
    ("ϕ", "%iphi", false),
    ("φ", "%ivarphi", false),
    ("χ", "%ichi", false),
    ("ψ", "%ipsi", false),
    ("ω", "%iomega", false),
    ("Γ", "%GAMMA", false),
    ("Δ", "%DELTA", false),
    ("Θ", "%THETA", false),
    ("Λ", "%LAMBDA", false),
    ("Ξ", "%XI", false),
    ("Π", "%PI", false),
    ("Σ", "%SIGMA", false),
    ("Υ", "%UPSILON", false),
    ("Φ", "%PHI", false),
    ("Ψ", "%PSI", false),
    ("Ω", "%OMEGA", false),
    ("′", "'", false),
    ("″", "''", false),
    ("∂", "partial", true),
    ("∇", "nabla", true),
    ("∞", "infinity", false),
    ("∅", "emptyset", false),
    ("∀", "forall", true),
    ("∃", "exists", true),
    ("¬", "neg", true),
    ("⊥", "ortho", true),
    ("±", "plusminus", true),
    ("∓", "minusplus", true),
    ("×", "times", true),
    ("∘", "circ", true),
    ("⋅", "cdot", true),
    ("·", "cdot", true),
    ("∩", "intersection", true),
    ("∪", "union", true),
    ("∨", "or", true),
    ("∧", "and", true),
    ("≤", "<=", true),
    ("≥", ">=", true),
    ("≠", "<>", true),
    ("≡", "equiv", true),
    ("≪", "ll", true),
    ("≫", "gg", true),
    ("∥", "parallel", true),
    ("⊂", "subset", true),
    ("⊃", "supset", true),
    ("≈", "approx", true),
    ("⊆", "subseteq", true),
    ("⊇", "supseteq", true),
    ("∈", "in", true),
    ("∋", "owns", true),
    ("∉", "notin", true),
    ("∝", "prop", true),
    ("←", "leftarrow", true),
    ("→", "toward", true),
    ("↔", "leftrightarrow", true),
    ("⇐", "dlarrow", true),
    ("⇒", "drarrow", true),
    ("⇔", "dlrarrow", true),
    ("↑", "uparrow", true),
    ("↓", "downarrow", true),
    ("↦", "mapsto", true),
    ("∑", "sum", false),
    ("∫", "int", false),
    ("…", "dotslow", true),
    ("⋯", "dotsaxis", true),
    ("⋮", "dotsvert", true),
    ("⋱", "dotsdown", true),
    ("−", "-", true),
    ("<", "<", true),
    (">", ">", true),
    ("+", "+", true),
    ("=", "=", true),
    ("/", "/", true),
    ("!", "!", true),
    (":", ":", true),
];

/// Infix operators that Pandoc spaces and completes with `{}` by their symbol,
/// also where TeX reads them as ordinary. `+` and `-` also have a prefix form,
/// so they take `{}` only after them.
const INFIX_SYMBOLS: &[&str] = &["×", "∘", "⋅", "·", "∩", "∪", "±", "∓", "⊥", "/"];
const PREFIX_OR_INFIX_SYMBOLS: &[&str] = &["+", "−"];
/// Symbols that stay set apart from an opening parenthesis or brace.
const SPACED_SYMBOLS: &[&str] = &["+", "!", ":"];

const BUILT_IN_FUNCTIONS: &[&str] = &["cos", "cosh", "cot", "exp", "ln", "log", "sin", "sinh"];

/// Stands for what StarMath cannot say. A formula with it is written as TeX.
const NOT_STARMATH: char = '\0';

struct Piece {
    text: String,
    /// Wants a space before it when it follows something.
    apart: bool,
    /// Wants a space after it when a letter, digit or word follows.
    word: bool,
    /// Wants a space on both sides, even next to parentheses.
    operator: bool,
    /// Wants a space before an opening parenthesis or bracket too.
    accented: bool,
    /// Wants a space before a large operator or a bar too.
    limited: bool,
    /// Wants no space after it, except before operators.
    closed: bool,
}

impl Piece {
    fn tight(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            apart: false,
            word: false,
            operator: false,
            accented: false,
            limited: false,
            closed: false,
        }
    }

    fn word(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            apart: true,
            word: true,
            operator: false,
            accented: false,
            limited: false,
            closed: false,
        }
    }
}

fn symbol(text: &str) -> Piece {
    SYMBOLS
        .iter()
        .find(|(symbol, _, _)| *symbol == text)
        .map_or_else(
            || Piece {
                // Closing delimiters separate from words even when TeX has no whitespace.
                word: matches!(text, ")" | "]" | "}" | "⟩" | "⌋" | "⌉" | "‖"),
                ..Piece::tight(text)
            },
            |(_, name, apart)| Piece {
                text: (*name).to_owned(),
                apart: *apart,
                // Primes and these two constants take no space after them.
                word: !matches!(*name, "'" | "''" | "infinity" | "emptyset"),
                accented: matches!(*name, "neg" | "forall" | "exists"),
                ..Piece::tight("")
            },
        )
}

fn fence(text: &str, left: bool) -> &str {
    match (text, left) {
        ("", _) => "none",
        ("{", _) => "lbrace",
        ("}", _) => "rbrace",
        ("|" | "∣", true) => "lline",
        ("|" | "∣", false) => "rline",
        ("∥", true) => "ldline",
        ("∥", false) => "rdline",
        ("⟦", _) => "ldbracket",
        ("⟧", _) => "rdbracket",
        ("⟨", _) => "langle",
        ("⟩", _) => "rangle",
        ("⌊", _) => "lfloor",
        ("⌋", _) => "rfloor",
        ("⌈", _) => "lceil",
        ("⌉", _) => "rceil",
        (text, _) => text,
    }
}

impl StarMath {
    pub(super) fn render(self, expression: &Expr) -> String {
        let formula = self.group(expression);
        if formula.contains(NOT_STARMATH) {
            return tex_writer::render(expression.sequence());
        }
        formula.trim_start().to_owned()
    }

    fn group(self, expression: &Expr) -> String {
        self.sequence(expression.sequence())
    }

    fn sequence(self, sequence: &[Expr]) -> String {
        self.sequence_with(sequence, true, &["{", "|", "∥", "∣"])
    }

    /// `is_completed` says whether operators at the ends get `{}` for the
    /// operand that they lack. Fences do without. Content between two of the
    /// `delimiters` becomes a fence.
    fn sequence_with(self, sequence: &[Expr], is_completed: bool, delimiters: &[&str]) -> String {
        let mut out = String::new();
        let mut word = false;
        let mut operator = false;
        let mut accented = false;
        let mut limited = false;
        let mut closed = false;
        let mut push = |piece: Piece| {
            if piece.text.is_empty() || piece.text == " " && operator {
                return;
            }
            let continues = operator
                || word
                    && piece.text.starts_with(|first: char| {
                        first.is_alphanumeric()
                            || matches!(first, '%' | '{')
                            || limited && matches!(first, '∏' | '⋃' | '⋂' | '|')
                            || accented && matches!(first, '(' | '[')
                    });
            let apart = piece.apart && (piece.operator || !(closed || out.ends_with(['(', '.'])));
            if !out.is_empty() && !out.ends_with(' ') && (apart || continues) {
                out.push(' ');
            }
            // Inside braces and fences too, such a symbol keeps its space.
            if out.is_empty() && piece.operator {
                out.push(' ');
            }
            out.push_str(&piece.text);
            word = piece.word;
            accented = piece.accented;
            limited = piece.limited;
            closed = piece.closed;
            operator = piece.operator || piece.text.ends_with([',', ';']);
        };
        let last = sequence.len().saturating_sub(1);
        let mut index = 0;
        while let Some(expression) = sequence.get(index) {
            if let Expr::Symbol(Class::Open | Class::Close, open) = expression
                && delimiters.contains(&open.as_str())
                && let Some(partner) = match open.as_str() {
                    "{" => Some("}"),
                    "|" => Some("|"),
                    "∥" => Some("∥"),
                    _ => None,
                }
                && let Some(offset) = sequence[index + 1..].iter().position(|candidate| {
                    let candidate = match candidate {
                        Expr::Script { base, .. } => base.as_ref(),
                        candidate => candidate,
                    };
                    matches!(candidate, Expr::Symbol(_, text) if text == partner)
                })
            {
                let end = index + 1 + offset;
                let fence = self.fenced(open, &sequence[index + 1..end], partner, &["{"]);
                push(match &sequence[end] {
                    Expr::Script { sub, sup, .. } => {
                        let mut text = format!("{{{}}}", fence.text);
                        for (mark, script) in [("_", sub), ("^", sup)] {
                            if let Some(script) = script {
                                text.push_str(&self.script(mark, script));
                            }
                        }
                        Piece { text, ..fence }
                    }
                    _ => fence,
                });
                index += offset + 2;
                continue;
            }
            if let Expr::Symbol(_, open) = expression
                && delimiters.contains(&open.as_str())
                && matches!(open.as_str(), "∣" | "∥")
                && let Some(offset) = sequence[index + 1..].iter().position(
                    |candidate| matches!(candidate, Expr::Symbol(_, text) if text == open),
                )
            {
                let end = index + 1 + offset;
                push(self.fenced(open, &sequence[index + 1..end], open, &["{"]));
                index += offset + 2;
                continue;
            }
            let joins = matches!(expression, Expr::Symbol(Class::Binary | Class::Relation, _));
            let symbol_text = match expression {
                Expr::Symbol(_, text) => text.as_str(),
                _ => "",
            };
            let infix = INFIX_SYMBOLS.contains(&symbol_text) || symbol_text == "∥";
            let signed = PREFIX_OR_INFIX_SYMBOLS.contains(&symbol_text);
            let leads = is_completed && (joins || infix) && index == 0;
            if leads {
                push(Piece::tight("{}"));
            }
            let mut piece = self.piece(expression);
            let apart = piece.apart;
            piece.operator = (joins || infix || SPACED_SYMBOLS.contains(&symbol_text))
                && symbol_text != "−"
                && apart;
            if symbol_text == "−" && !(is_completed && index == last) {
                let opens = index
                    .checked_sub(1)
                    .is_some_and(|before| matches!(sequence[before], Expr::Symbol(Class::Open, _)));
                match sequence.get(index + 1) {
                    Some(Expr::Symbol(Class::Close | Class::Punctuation, _)) => piece.apart = false,
                    Some(Expr::Script { base, .. })
                        if matches!(base.as_ref(), Expr::Symbol(Class::Close, _)) =>
                    {
                        piece.apart = !opens;
                        piece.operator = true;
                    }
                    _ if opens => piece.apart = false,
                    _ => {
                        // After an operand it is a difference, else a sign.
                        piece.operator = index.checked_sub(1).is_some_and(|before| {
                            !matches!(
                                sequence[before],
                                Expr::Symbol(
                                    Class::Binary | Class::Relation | Class::Punctuation,
                                    _
                                )
                            )
                        });
                    }
                }
            }
            if symbol_text == "−"
                && matches!(
                    sequence.get(index + 1),
                    Some(Expr::Fraction(..) | Expr::Root(..))
                )
            {
                piece.word = false;
            }
            if leads && !apart {
                // Pandoc separates its implicit empty group from an unlisted leading operator.
                piece.apart = true;
            }
            let completes = is_completed && (joins || infix || signed) && index == last;
            if completes && signed {
                piece.text.push_str("{}");
            }
            push(piece);
            if completes && !signed {
                push(Piece::word("{}"));
            }
            index += 1;
        }
        out.trim_end().to_owned()
    }

    fn fenced(self, open: &str, content: &[Expr], close: &str, delimiters: &[&str]) -> Piece {
        let content = match content {
            [single] => self
                .lone_operator_text(single)
                .unwrap_or_else(|| self.sequence(content).trim_start().to_owned()),
            _ => self
                .sequence_with(content, false, delimiters)
                .trim_start()
                .to_owned(),
        };
        Piece::word(format!(
            "left {} {} right {}",
            fence(open, true),
            content,
            fence(close, false)
        ))
    }

    /// An operand: braced unless it is a single token.
    fn operand(self, expression: &Expr) -> String {
        let text = self.group(expression);
        match expression {
            Expr::Number(_) | Expr::Identifier(_) | Expr::Function(_) | Expr::Text(..) => text,
            Expr::Symbol(Class::Ordinary | Class::Operator, _) => text.trim_start().to_owned(),
            Expr::Symbol(_, name) if symbol(name).text.starts_with(char::is_alphabetic) => {
                symbol(name).text
            }
            Expr::Script { base, .. } if matches!(base.as_ref(), Expr::Identifier(_)) => text,
            _ => format!("{{{text}}}"),
        }
    }

    /// A lone operator stays bare in roots, accents and fences.
    fn lone_operator_text(self, expression: &Expr) -> Option<String> {
        match expression {
            Expr::Symbol(class, name)
                if class.is_spaced()
                    || name == "∥"
                    || INFIX_SYMBOLS.contains(&name.as_str())
                    || PREFIX_OR_INFIX_SYMBOLS.contains(&name.as_str()) =>
            {
                Some(self.piece(expression).text)
            }
            _ => None,
        }
    }

    /// A lone operator used as a script or fraction part needs empty operands.
    fn completed_operator(self, expression: &Expr) -> Option<String> {
        let text = self.lone_operator_text(expression)?;
        Some(if matches!(text.as_str(), "+" | "-") {
            format!("{{}}{text}{{}}")
        } else {
            format!("{{}} {text} {{}}")
        })
    }

    /// Fractions and roots stand in a fraction without braces.
    fn fraction_part(self, expression: &Expr) -> String {
        match expression {
            Expr::Fraction(..) | Expr::Root(..) => self.group(expression),
            _ => self.operator_operand(expression),
        }
    }

    fn operator_operand(self, expression: &Expr) -> String {
        self.completed_operator(expression).map_or_else(
            || self.operand(expression),
            |content| format!("{{{content}}}"),
        )
    }

    fn root_content(self, expression: &Expr) -> String {
        self.lone_operator_text(expression)
            .map_or_else(|| self.group(expression), |text| format!(" {text} "))
    }

    fn script(self, mark: &str, script: &Expr) -> String {
        if let Expr::Symbol(Class::Operator, primes) = script {
            match primes.as_str() {
                "′" => return "'".into(),
                "″" => return "''".into(),
                "‴" => return "'''".into(),
                _ => {}
            }
        }
        let text = match script {
            Expr::Symbol(_, name) if name == "∘" => symbol(name).text,
            Expr::Script { .. } => format!("{{{}}}", self.group(script)),
            _ => self.operator_operand(script),
        };
        format!("{mark}{text}")
    }

    fn scripted(
        self,
        base: &Expr,
        [low, high]: [&str; 2],
        first: &Option<Box<Expr>>,
        second: &Option<Box<Expr>>,
    ) -> Piece {
        let mut text = match base {
            Expr::Identifier(name) if name.is_empty() => "{}".to_owned(),
            Expr::Group(children) if children.is_empty() => "{}".to_owned(),
            Expr::Function(_) | Expr::Symbol(..) => self.piece(base).text,
            Expr::Script { .. } => format!("{{{}}}", self.group(base)),
            _ => self.operand(base),
        };
        if let Some(script) = first {
            text.push_str(&self.script(low, script));
        }
        if let Some(script) = second {
            text.push_str(&self.script(high, script));
        }
        Piece {
            text,
            apart: matches!(base, Expr::Function(_)),
            word: true,
            limited: matches!(base, Expr::Symbol(Class::Operator, _)),
            ..Piece::tight("")
        }
    }

    fn with_limits(
        self,
        mut base: Piece,
        under: &Option<Box<Expr>>,
        over: &Option<Box<Expr>>,
    ) -> Piece {
        let limit = |content: &Expr| match self.group(content) {
            empty if empty.is_empty() => "{}".to_owned(),
            text => text,
        };
        if let Some(under) = under {
            base.text.push_str(&format!(" from {}", limit(under)));
        }
        if let Some(over) = over {
            base.text.push_str(&format!(" to {}", limit(over)));
        }
        base.word = true;
        base.limited = true;
        base.accented = true;
        base
    }

    fn styled(self, style: Style, children: &[Expr]) -> Piece {
        // Upright bold is one attribute pair here, not two nested ones.
        if style == Style::Normal
            && let [Expr::Styled(Style::Bold, inner)] = children
        {
            return self.styled(Style::Bold, inner);
        }
        let letters: Option<String> = children
            .iter()
            .map(|child| match child {
                Expr::Identifier(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        if style == Style::Normal
            && children.len() != 1
            && let Some(letters) = letters
        {
            return Piece::tight(format!("\"{letters}\""));
        }
        let content = match style {
            Style::DoubleStruck | Style::Script | Style::Fraktur => children
                .iter()
                .map(|child| match child {
                    Expr::Identifier(text) | Expr::Number(text) => {
                        Expr::Identifier(restyle(style, text))
                    }
                    other => other.clone(),
                })
                .collect(),
            _ => children.to_vec(),
        };
        let text = self.sequence(&content);
        let is_letter = style == Style::Normal
            && matches!(content.as_slice(), [Expr::Identifier(name)] if name.chars().count() == 1);
        let text = if is_letter || text.chars().count() == 1 {
            text
        } else {
            format!("{{{text}}}")
        };
        let command = match style {
            Style::Normal | Style::DoubleStruck | Style::Script | Style::Fraktur => "nitalic",
            Style::Bold => "bold nitalic",
            Style::Italic => "ital",
            Style::BoldItalic => "bold ital",
            Style::Monospace => "font fixed nitalic",
            Style::SansSerif => "font sans nitalic",
        };
        Piece::word(format!("{command} {text}"))
    }

    fn array(self, array: &Array) -> Piece {
        let width = if array.columns.is_empty() {
            array.rows.first().map_or(0, Vec::len)
        } else {
            array.columns.len()
        };
        let rows: Vec<_> = array
            .rows
            .iter()
            .map(|row| {
                let cells: Vec<_> = (0..row.len().max(width))
                    .map(|index| (index, row.get(index).map_or(&[][..], Vec::as_slice)))
                    .map(|(index, cell)| {
                        let alignment = match array.columns.get(index) {
                            Some(ColumnAlignment::Left) => "alignl ",
                            Some(ColumnAlignment::Right) => "alignr ",
                            Some(ColumnAlignment::Center) => "alignc ",
                            // Cells past the given columns are centered.
                            None if !array.columns.is_empty() => "alignc ",
                            None => "",
                        };
                        let content = self.sequence(cell);
                        let content = content.trim_start();
                        let content = if content.is_empty() { "{}" } else { content };
                        format!("{alignment}{content}")
                    })
                    .collect();
                cells.join(" # ")
            })
            .collect();
        Piece::word(format!("matrix {{ {} }}", rows.join(" ## ")))
    }

    fn piece(self, expression: &Expr) -> Piece {
        let tex = || Piece::tight(NOT_STARMATH);
        match expression {
            Expr::Number(text) => Piece::tight(text),
            Expr::Identifier(text) | Expr::Symbol(_, text) => symbol(text),
            Expr::Function(text) if BUILT_IN_FUNCTIONS.contains(&text.as_str()) => {
                Piece::word(text)
            }
            Expr::Function(text) if text.chars().all(char::is_alphanumeric) => {
                Piece::word(format!("func {text}"))
            }
            Expr::Function(text) => Piece::word(format!("func \"{text}\"")),
            Expr::Space(thousandths) => match thousandths {
                ..=0 => Piece::tight(""),
                1..=950 => Piece::tight(" "),
                951..=1999 => Piece::word("~"),
                _ => Piece::word("~~"),
            },
            Expr::Group(children) if children.is_empty() => Piece::tight("{}"),
            Expr::Group(children) => Piece::tight(format!("{{{}}}", self.sequence(children))),
            Expr::Delimited(open, content, close) => self.fenced(open, content, close, &[]),
            Expr::Middle(text) => Piece::word(if text == "|" { "mline" } else { text }),
            Expr::Script { base, sub, sup } => self.scripted(base, ["_", "^"], sub, sup),
            Expr::Stacked {
                limits: Limits::Movable,
                base,
                under,
                over,
            } if !self.display => self.scripted(base, ["_", "^"], under, over),
            Expr::Stacked {
                limits,
                base,
                under,
                over,
            } => match (base.as_ref(), under, over) {
                // Only these functions have limits in StarMath.
                (Expr::Function(name), _, _)
                    if matches!(name.as_str(), "lim" | "liminf" | "limsup") =>
                {
                    self.with_limits(Piece::word(name), under, over)
                }
                (Expr::Symbol(Class::Operator, name), Some(_), _)
                    if matches!(name.as_str(), "∐" | "⋁" | "⋀" | "⨆") =>
                {
                    Piece {
                        word: false,
                        ..self.scripted(base, ["_", "^"], under, over)
                    }
                }
                (Expr::Symbol(Class::Operator, _), _, _) => {
                    let base = match self.piece(base) {
                        Piece { text, .. } if text == "∏" => Piece::tight("prod"),
                        Piece { text, .. } if text == "⋃" => Piece::word("oper ∪"),
                        Piece { text, .. } if text == "⋂" => Piece::word("oper ∩"),
                        piece => piece,
                    };
                    self.with_limits(base, under, over)
                }
                (Expr::Function(_), _, _) | (Expr::Symbol(Class::Relation, _), _, _)
                    if *limits == Limits::Fixed || matches!(base.as_ref(), Expr::Function(_)) =>
                {
                    let mut text = match base.as_ref() {
                        Expr::Function(_) => format!("{{{}}}", self.piece(base).text),
                        base => self.piece(base).text,
                    };
                    if text.starts_with('=') {
                        return if over.is_none() {
                            Piece {
                                word: false,
                                ..self.scripted(base, ["_", "^"], under, over)
                            }
                        } else {
                            tex()
                        };
                    }
                    if let Some(under) = under {
                        text.push_str(&format!(" csub {{{}}}", self.group(under)));
                    }
                    if let Some(over) = over {
                        text.push_str(&format!(" csup {{{}}}", self.group(over)));
                    }
                    Piece::word(text)
                }
                (base, Some(mark), None) if matches!(mark.as_ref(), Expr::Symbol(_, text) if text == "⏝") => {
                    self.scripted(base, ["_", "^"], under, over)
                }
                // A script on the side of the brace is its label.
                (Expr::Accent { mark, base, .. }, _, _) if matches!(mark.as_str(), "⏟" | "⎵") =>
                {
                    let brace = self.brace(base, "underbrace", under.as_deref());
                    self.with_side_script(brace, "csup", over.as_deref())
                }
                (Expr::Accent { mark, base, .. }, _, _) if matches!(mark.as_str(), "⏞" | "⎴") =>
                {
                    let brace = self.brace(base, "overbrace", over.as_deref());
                    self.with_side_script(brace, "csub", under.as_deref())
                }
                (base, Some(_), None) if !matches!(base, Expr::Stacked { .. }) => Piece {
                    word: false,
                    ..self.scripted(base, ["_", "^"], under, over)
                },
                _ => tex(),
            },
            Expr::Accent { mark, base, .. } => {
                let command = match mark.as_str() {
                    "\u{302}" => "hat",
                    "\u{303}" => "tilde",
                    "\u{203e}" => "bar",
                    "\u{307}" => "dot",
                    "\u{308}" => "ddot",
                    "\u{30c}" => "check",
                    "\u{306}" => "breve",
                    "→" => "vec",
                    "¯" => "overline",
                    "_" => "underline",
                    "⏞" | "⎴" => return self.brace(base, "overbrace", None),
                    "⏟" | "⎵" => return self.brace(base, "underbrace", None),
                    _ => {
                        let command = tex_writer::render(std::slice::from_ref(expression));
                        return if command.is_empty() || mark == "\u{20ee}" {
                            Piece::tight(format!("\\overset{{{mark}}}{{{}}}", self.group(base)))
                        } else {
                            tex()
                        };
                    }
                };
                let base = self
                    .lone_operator_text(base)
                    .unwrap_or_else(|| self.operand(base));
                Piece {
                    accented: command != "underline",
                    ..Piece::word(format!("{command} {base}"))
                }
            }
            Expr::Fraction(FractionKind::NoLine, numerator, denominator) => Piece::word(format!(
                "binom{{{}}}{{{}}}",
                self.completed_operator(numerator)
                    .unwrap_or_else(|| self.group(numerator)),
                self.completed_operator(denominator)
                    .unwrap_or_else(|| self.group(denominator))
            )),
            Expr::Fraction(kind, numerator, denominator) => {
                let small = match kind {
                    FractionKind::Display => false,
                    FractionKind::Text => true,
                    _ => !self.display,
                };
                Piece::tight(format!(
                    "{}{{{} over {}}}",
                    if small { "size*0.7 " } else { "" },
                    self.fraction_part(numerator),
                    self.fraction_part(denominator)
                ))
            }
            Expr::Root(None, radicand) => {
                Piece::tight(format!("sqrt {{{}}}", self.root_content(radicand)))
            }
            Expr::Root(Some(index), radicand) => Piece::tight(format!(
                "nroot {{{}}} {{{}}}",
                self.group(index),
                self.root_content(radicand)
            )),
            Expr::Scaled(_, inner) => match inner.as_ref() {
                Expr::Symbol(_, text) if text == "|" => Piece::tight("mline"),
                Expr::Symbol(Class::Open | Class::Close, text)
                    if !symbol(text).text.ends_with(char::is_alphabetic) =>
                {
                    Piece {
                        word: false,
                        closed: true,
                        ..symbol(text)
                    }
                }
                inner => self.piece(inner),
            },
            Expr::Array(array) => self.array(array),
            Expr::Text(style, text) => {
                let quoted = || format!("\"{}\"", text.replace('"', "\\\""));
                // What follows needs no space after a quotation mark or brace.
                let closed = |text| Piece {
                    word: false,
                    ..Piece::word(text)
                };
                match style {
                    Style::Bold | Style::BoldItalic => closed(format!("bold {{{}}}", quoted())),
                    Style::Italic if text.chars().count() == 1 => {
                        Piece::word(format!("ital {text}"))
                    }
                    Style::Italic => closed(format!("ital {{{text}}}")),
                    Style::Monospace => closed(format!("font fixed {}", quoted())),
                    Style::SansSerif => closed(format!("font sans {}", quoted())),
                    _ => Piece::tight(quoted()),
                }
            }
            Expr::Styled(style, children) => self.styled(*style, children),
            Expr::Phantom(inner) => Piece::tight(format!("phantom {}", self.operand(inner))),
            Expr::Boxed(_) | Expr::Struck(Strike::Up | Strike::Down | Strike::Cross, _) => tex(),
        }
    }

    fn with_side_script(self, base: Piece, command: &str, script: Option<&Expr>) -> Piece {
        match script {
            Some(script) => Piece::tight(format!(
                "{} {command} {{{}}}",
                base.text,
                self.group(script)
            )),
            None => base,
        }
    }

    fn brace(self, base: &Expr, command: &str, label: Option<&Expr>) -> Piece {
        let bare = |part: &Expr| {
            self.lone_operator_text(part)
                .unwrap_or_else(|| self.operand(part))
        };
        let label = label.map_or_else(|| "{}".to_owned(), bare);
        Piece::tight(format!("{{{} {command} {label}}}", bare(base)))
    }
}
