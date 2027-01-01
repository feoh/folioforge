//! StarMath, the formula language of OpenDocument editors.
use std::cell::Cell;

use super::{
    Array, Class, ColumnAlignment, Expr, FractionKind, Limits, Strike, Style, mathml::restyle,
    symbols::STRETCHY, tex_writer,
};

/// How a formula is written, and what its context asks for.
#[derive(Clone, Copy)]
struct StarMath<'a> {
    /// Movable limits are drawn above and below their base, not beside it.
    display: bool,
    /// Parts of fractions in a left or right aligned cell are centered.
    centers_fractions: bool,
    /// Set by a part that StarMath cannot express.
    unsupported: &'a Cell<bool>,
}

/// StarMath for a formula. One that it cannot express stays TeX as a whole.
pub(super) fn render(expression: &Expr, display: bool) -> String {
    let unsupported = Cell::new(false);
    let writer = StarMath {
        display,
        centers_fractions: false,
        unsupported: &unsupported,
    };
    let text = writer.group(expression);
    if unsupported.get() {
        tex_writer::render(expression.sequence())
    } else {
        text.trim().to_owned()
    }
}

/// What a part starts with, for the space before it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Lead {
    /// A letter, a number or a part with scripts.
    Token,
    /// A sign, a closing delimiter or a brace.
    Mark,
    /// A function or a font command.
    Command,
    /// A prefix or infix word, or an accent.
    Prefix,
    Operator,
    Minus,
    Comma,
    Open,
    Fence,
    Fraction,
    Root,
    /// A wide space, or text with a font command.
    Gap,
    Matrix,
}

/// What a part ends with, for the space after it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Trail {
    Operator,
    /// Limits, which stay apart from all that follows.
    Limits,
    Greek,
    /// Scripts of a sum, a product, a union, an intersection or an integral.
    BigScript,
    Command,
    Fence,
    /// A fence of two plain bars, which a minus sign follows without a space.
    Bars,
    Close,
    Accent,
    /// `or`, `and` and the differential signs.
    Infix,
    /// `neg` and the quantifiers.
    Prefix,
    /// A minus sign without a left operand, or a label above or below.
    Minus,
    Token,
    Mark,
    /// An opening delimiter, or an operator that StarMath has no name for.
    Bare,
}

impl Trail {
    /// Whether Pandoc writes a space between two neighbors.
    fn separates(self, lead: Lead) -> bool {
        use Lead::{Comma, Command, Fence, Fraction, Matrix, Minus, Open, Operator, Prefix, Token};
        match self {
            Self::Operator | Self::Limits => true,
            Self::Greek => !matches!(lead, Lead::Mark | Open | Fence | Fraction | Matrix),
            Self::BigScript => !matches!(lead, Lead::Mark | Comma | Open | Matrix),
            Self::Command => !matches!(lead, Lead::Mark | Comma | Open | Fraction | Matrix),
            Self::Fence => matches!(
                lead,
                Token | Command | Prefix | Operator | Minus | Fence | Matrix
            ),
            Self::Bars => lead != Minus && Self::Fence.separates(lead),
            Self::Close => matches!(lead, Token | Command | Prefix | Operator | Minus | Matrix),
            Self::Accent => matches!(lead, Token | Command | Operator | Minus | Open | Lead::Root),
            Self::Infix => matches!(lead, Token | Command | Operator | Minus | Open),
            Self::Prefix => matches!(lead, Token | Command | Operator | Open),
            Self::Minus => matches!(lead, Token | Command | Operator | Minus),
            Self::Token => !matches!(lead, Token | Lead::Mark | Comma | Open | Fraction | Matrix),
            Self::Mark => matches!(lead, Operator | Minus),
            Self::Bare => lead == Operator,
        }
    }
}

/// Names for symbols, how they start and how they end.
const SYMBOLS: &[(&str, &str, Lead, Trail)] = &[
    ("α", "%ialpha", Lead::Token, Trail::Greek),
    ("β", "%ibeta", Lead::Token, Trail::Greek),
    ("γ", "%igamma", Lead::Token, Trail::Greek),
    ("δ", "%idelta", Lead::Token, Trail::Greek),
    ("ϵ", "%iepsilon", Lead::Token, Trail::Greek),
    ("ε", "%ivarepsilon", Lead::Token, Trail::Greek),
    ("ζ", "%izeta", Lead::Token, Trail::Greek),
    ("η", "%ieta", Lead::Token, Trail::Greek),
    ("θ", "%itheta", Lead::Token, Trail::Greek),
    ("ϑ", "%ivartheta", Lead::Token, Trail::Greek),
    ("ι", "%iiota", Lead::Token, Trail::Greek),
    ("κ", "%ikappa", Lead::Token, Trail::Greek),
    ("λ", "%ilambda", Lead::Token, Trail::Greek),
    ("μ", "%imu", Lead::Token, Trail::Greek),
    ("ν", "%inu", Lead::Token, Trail::Greek),
    ("ξ", "%ixi", Lead::Token, Trail::Greek),
    ("ο", "%iomicron", Lead::Token, Trail::Greek),
    ("π", "%ipi", Lead::Token, Trail::Greek),
    ("ϖ", "%ivarpi", Lead::Token, Trail::Greek),
    ("ρ", "%irho", Lead::Token, Trail::Greek),
    ("𝜚", "%ivarrho", Lead::Token, Trail::Greek),
    ("σ", "%isigma", Lead::Token, Trail::Greek),
    ("𝜍", "%ivarsigma", Lead::Token, Trail::Greek),
    ("τ", "%itau", Lead::Token, Trail::Greek),
    ("υ", "%iupsilon", Lead::Token, Trail::Greek),
    ("ϕ", "%iphi", Lead::Token, Trail::Greek),
    ("φ", "%ivarphi", Lead::Token, Trail::Greek),
    ("χ", "%ichi", Lead::Token, Trail::Greek),
    ("ψ", "%ipsi", Lead::Token, Trail::Greek),
    ("ω", "%iomega", Lead::Token, Trail::Greek),
    ("Γ", "%GAMMA", Lead::Token, Trail::Greek),
    ("Δ", "%DELTA", Lead::Token, Trail::Greek),
    ("Θ", "%THETA", Lead::Token, Trail::Greek),
    ("Λ", "%LAMBDA", Lead::Token, Trail::Greek),
    ("Ξ", "%XI", Lead::Token, Trail::Greek),
    ("Π", "%PI", Lead::Token, Trail::Greek),
    ("Σ", "%SIGMA", Lead::Token, Trail::Greek),
    ("Υ", "%UPSILON", Lead::Token, Trail::Greek),
    ("Φ", "%PHI", Lead::Token, Trail::Greek),
    ("Ψ", "%PSI", Lead::Token, Trail::Greek),
    ("Ω", "%OMEGA", Lead::Token, Trail::Greek),
    ("′", "'", Lead::Mark, Trail::Mark),
    ("″", "''", Lead::Mark, Trail::Mark),
    ("∂", "partial", Lead::Prefix, Trail::Infix),
    ("∇", "nabla", Lead::Prefix, Trail::Infix),
    ("∞", "infinity", Lead::Mark, Trail::Mark),
    ("∅", "emptyset", Lead::Mark, Trail::Mark),
    ("∀", "forall", Lead::Prefix, Trail::Prefix),
    ("∃", "exists", Lead::Prefix, Trail::Prefix),
    ("¬", "neg", Lead::Prefix, Trail::Prefix),
    ("⊥", "ortho", Lead::Operator, Trail::Operator),
    ("±", "plusminus", Lead::Operator, Trail::Operator),
    ("∓", "minusplus", Lead::Operator, Trail::Operator),
    ("×", "times", Lead::Operator, Trail::Operator),
    ("∘", "circ", Lead::Operator, Trail::Operator),
    ("⋅", "cdot", Lead::Operator, Trail::Operator),
    ("·", "cdot", Lead::Operator, Trail::Operator),
    ("∩", "intersection", Lead::Operator, Trail::Operator),
    ("∪", "union", Lead::Operator, Trail::Operator),
    ("∨", "or", Lead::Prefix, Trail::Infix),
    ("∧", "and", Lead::Prefix, Trail::Infix),
    ("≤", "<=", Lead::Operator, Trail::Operator),
    ("≥", ">=", Lead::Operator, Trail::Operator),
    ("≠", "<>", Lead::Operator, Trail::Operator),
    ("≡", "equiv", Lead::Operator, Trail::Operator),
    ("≪", "ll", Lead::Operator, Trail::Operator),
    ("≫", "gg", Lead::Operator, Trail::Operator),
    ("∥", "parallel", Lead::Operator, Trail::Operator),
    ("⊂", "subset", Lead::Operator, Trail::Operator),
    ("⊃", "supset", Lead::Operator, Trail::Operator),
    ("≈", "approx", Lead::Operator, Trail::Operator),
    ("⊆", "subseteq", Lead::Operator, Trail::Operator),
    ("⊇", "supseteq", Lead::Operator, Trail::Operator),
    ("∈", "in", Lead::Operator, Trail::Operator),
    ("∋", "owns", Lead::Operator, Trail::Operator),
    ("∉", "notin", Lead::Operator, Trail::Operator),
    ("∝", "prop", Lead::Operator, Trail::Operator),
    ("←", "leftarrow", Lead::Operator, Trail::Operator),
    ("→", "toward", Lead::Operator, Trail::Operator),
    ("↔", "leftrightarrow", Lead::Operator, Trail::Operator),
    ("⇐", "dlarrow", Lead::Operator, Trail::Operator),
    ("⇒", "drarrow", Lead::Operator, Trail::Operator),
    ("⇔", "dlrarrow", Lead::Operator, Trail::Operator),
    ("↑", "uparrow", Lead::Operator, Trail::Operator),
    ("↓", "downarrow", Lead::Operator, Trail::Operator),
    ("↦", "mapsto", Lead::Operator, Trail::Operator),
    ("∑", "sum", Lead::Mark, Trail::Operator),
    ("∫", "int", Lead::Mark, Trail::Operator),
    ("…", "dotslow", Lead::Operator, Trail::Operator),
    ("⋯", "dotsaxis", Lead::Operator, Trail::Operator),
    ("⋮", "dotsvert", Lead::Operator, Trail::Operator),
    ("⋱", "dotsdown", Lead::Operator, Trail::Operator),
    ("⋰", "dotsup", Lead::Operator, Trail::Operator),
    ("−", "-", Lead::Minus, Trail::Operator),
    ("<", "<", Lead::Operator, Trail::Operator),
    (">", ">", Lead::Operator, Trail::Operator),
    ("+", "+", Lead::Operator, Trail::Operator),
    ("=", "=", Lead::Operator, Trail::Operator),
    ("/", "/", Lead::Operator, Trail::Operator),
    ("!", "!", Lead::Operator, Trail::Operator),
    (":", ":", Lead::Operator, Trail::Operator),
];

/// Infix operators that Pandoc spaces and completes with `{}` by their symbol,
/// also where TeX reads them as ordinary. `+` and `-` also have a prefix form,
/// so they take `{}` only after them.
const INFIX_SYMBOLS: &[&str] = &["×", "∘", "⋅", "·", "∩", "∪", "±", "∓", "⊥", "/"];
const PREFIX_OR_INFIX_SYMBOLS: &[&str] = &["+", "−"];

const BUILT_IN_FUNCTIONS: &[&str] = &["cos", "cosh", "cot", "exp", "ln", "log", "sin", "sinh"];

struct Piece {
    text: String,
    lead: Lead,
    trail: Trail,
}

impl Piece {
    fn new(text: impl Into<String>, lead: Lead, trail: Trail) -> Self {
        Self {
            text: text.into(),
            lead,
            trail,
        }
    }

    fn token(text: impl Into<String>) -> Self {
        Self::new(text, Lead::Token, Trail::Token)
    }

    fn mark(text: impl Into<String>) -> Self {
        Self::new(text, Lead::Mark, Trail::Mark)
    }

    fn command(text: impl Into<String>) -> Self {
        Self::new(text, Lead::Command, Trail::Command)
    }

    fn operator(text: impl Into<String>) -> Self {
        Self::new(text, Lead::Operator, Trail::Operator)
    }
}

fn named_symbol(text: &str) -> Option<Piece> {
    SYMBOLS
        .iter()
        .find(|(symbol, ..)| *symbol == text)
        .map(|(_, name, lead, trail)| Piece::new(*name, *lead, *trail))
}

fn symbol(class: Class, text: &str) -> Piece {
    named_symbol(text).unwrap_or_else(|| {
        let (lead, trail) = match (class, text) {
            (_, "|") => (Lead::Open, Trail::Bare),
            (_, "," | ";") => (Lead::Comma, Trail::Operator),
            (_, ".") => (Lead::Comma, Trail::Mark),
            (Class::Open, _) => (Lead::Open, Trail::Bare),
            (Class::Close, _) => (Lead::Mark, Trail::Close),
            (Class::Operator | Class::Binary | Class::Relation, _) => (Lead::Mark, Trail::Bare),
            _ => (Lead::Mark, Trail::Mark),
        };
        Piece::new(text, lead, trail)
    })
}

/// Whether two parts would join into a name of their own. Pandoc writes some of
/// them, such as `orneg` for `or neg`, but LibreOffice reads them as one name.
fn joins_names(before: &Piece, after: &Piece) -> bool {
    // A letter or a number stands for itself.
    let is_plain = |piece: &Piece| {
        piece.lead == Lead::Token
            && piece.trail == Trail::Token
            && (piece.text.chars().count() == 1
                || piece
                    .text
                    .chars()
                    .all(|character| character.is_ascii_digit()))
    };
    if is_plain(before) && is_plain(after) {
        return false;
    }
    let (before, after) = (&before.text, &after.text);
    let is_letter = |character: &char| character.is_alphabetic();
    let start = after.chars().take_while(is_letter).count();
    let end = before.chars().rev().take_while(is_letter).count();
    // A command in `before` sees only its last argument.
    start > 0 && end > 0 && (end > 1 || start > 1 || before.contains([' ', '%']))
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

impl StarMath<'_> {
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
        let mut previous: Option<Piece> = None;
        let mut push = |piece: Piece| {
            let after_operator = previous
                .as_ref()
                .is_some_and(|previous| matches!(previous.trail, Trail::Operator | Trail::Limits));
            if piece.text.is_empty() || piece.text == " " && (after_operator || out.ends_with(' '))
            {
                return;
            }
            let apart = previous
                .as_ref()
                .map_or(piece.lead == Lead::Operator, |previous| {
                    previous.trail.separates(piece.lead) || joins_names(previous, &piece)
                });
            if apart && !out.ends_with(' ') {
                out.push(' ');
            }
            out.push_str(&piece.text);
            previous = Some(piece);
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
                let mut fence = self.fenced(open, &sequence[index + 1..end], partner, &["{"]);
                if open == "|" {
                    fence.trail = Trail::Bars;
                }
                push(match &sequence[end] {
                    Expr::Script { sub, sup, .. } => {
                        let mut text = format!("{{{}}}", fence.text);
                        for (mark, script) in [("_", sub), ("^", sup)] {
                            if let Some(script) = script {
                                text.push_str(&self.script(mark, script));
                            }
                        }
                        Piece::new(text, Lead::Open, Trail::Command)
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
            let mut piece = self.piece(expression);
            if leads {
                push(Piece::mark("{}"));
                // The implicit operand stays apart from the operator.
                piece.lead = Lead::Operator;
                piece.text = piece.text.trim_start().to_owned();
            }
            if symbol_text == "−" && !(is_completed && index == last) {
                let opens = index
                    .checked_sub(1)
                    .is_some_and(|before| matches!(sequence[before], Expr::Symbol(Class::Open, _)));
                match sequence.get(index + 1) {
                    Some(Expr::Symbol(Class::Close | Class::Punctuation, _)) => {
                        piece.lead = Lead::Mark;
                        piece.trail = Trail::Mark;
                    }
                    Some(Expr::Script { base, .. })
                        if matches!(base.as_ref(), Expr::Symbol(Class::Close, _)) =>
                    {
                        piece.lead = if opens { Lead::Mark } else { Lead::Minus };
                    }
                    _ => {
                        // After an operand it is a difference, else a sign.
                        let is_difference = index.checked_sub(1).is_some_and(|before| {
                            !matches!(
                                sequence[before],
                                Expr::Symbol(
                                    Class::Binary
                                        | Class::Relation
                                        | Class::Punctuation
                                        | Class::Open,
                                    _
                                )
                            )
                        });
                        if !is_difference {
                            piece.trail = Trail::Minus;
                        }
                    }
                }
            }
            let completes = is_completed && (joins || infix || signed) && index == last;
            if completes && signed {
                piece.text.push_str("{}");
                piece.trail = Trail::Mark;
            }
            if completes && !signed {
                piece.text.truncate(piece.text.trim_end().len());
            }
            push(piece);
            if completes && !signed {
                push(Piece::new("{}", Lead::Operator, Trail::Mark));
            }
            index += 1;
        }
        if previous.is_some_and(|piece| piece.trail == Trail::Operator) && !out.ends_with(' ') {
            out.push(' ');
        }
        out
    }

    fn fenced(self, open: &str, content: &[Expr], close: &str, delimiters: &[&str]) -> Piece {
        let content = match content {
            [single] => self
                .lone_operator_text(single)
                .unwrap_or_else(|| self.sequence(content)),
            _ => self.sequence_with(content, false, delimiters),
        };
        Piece::new(
            format!(
                "left {} {} right {}",
                fence(open, true),
                content.trim(),
                fence(close, false)
            ),
            Lead::Fence,
            Trail::Fence,
        )
    }

    /// An operand: braced unless it is a single token.
    fn operand(self, expression: &Expr) -> String {
        match expression {
            Expr::Symbol(class, text) => symbol(*class, text).text,
            Expr::Number(_) | Expr::Identifier(_) | Expr::Function(_) | Expr::Text(..) => {
                self.group(expression)
            }
            Expr::Space(_) => format!("{{{}}}", self.group(expression).trim_end()),
            _ => self.braced(expression, &self.group(expression)),
        }
    }

    /// A fraction in its full size has braces of its own.
    fn braced(self, expression: &Expr, text: &str) -> String {
        match expression {
            Expr::Fraction(FractionKind::Display, ..) => text.to_owned(),
            Expr::Fraction(FractionKind::Normal, ..) if self.display => text.to_owned(),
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
        Some(if text.is_empty() {
            "{} {}".to_owned()
        } else if matches!(text.as_str(), "+" | "-") {
            format!("{{}}{text}{{}}")
        } else {
            format!("{{}} {} {{}}", text.trim())
        })
    }

    /// Only a group and a completed operator need braces in a fraction.
    fn fraction_part(self, expression: &Expr) -> String {
        let writer = StarMath {
            centers_fractions: false,
            ..self
        };
        let text = match (writer.completed_operator(expression), expression) {
            (Some(text), _) => format!("{{{text}}}"),
            (None, Expr::Group(_)) => format!("{{{}}}", writer.group(expression)),
            _ if writer.piece(expression).trail == Trail::Limits => {
                format!("{} ", writer.group(expression))
            }
            _ => writer.group(expression),
        };
        if !self.centers_fractions {
            return text;
        }
        let text = if matches!(expression, Expr::Group(_)) {
            text
        } else {
            text.trim().to_owned()
        };
        if text == "{}" {
            return "{alignc {}}".into();
        }
        if matches!(expression, Expr::Group(_))
            || text.starts_with("{{}")
            || text.chars().count() == 1
        {
            format!("{{alignc {text}}}")
        } else {
            format!("{{alignc {}}}", writer.braced(expression, &text))
        }
    }

    fn operator_operand(self, expression: &Expr) -> String {
        self.completed_operator(expression).map_or_else(
            || self.operand(expression),
            |content| format!("{{{content}}}"),
        )
    }

    fn root_content(self, expression: &Expr) -> String {
        let text = self.lone_operator_text(expression).map_or_else(
            || self.group(expression),
            |text| match text.as_str() {
                "" => text,
                _ => format!(" {text} "),
            },
        );
        self.braced(expression, &text)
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
            Expr::Symbol(class, name) if name == "∘" => symbol(*class, name).text,
            Expr::Styled(Style::Normal, content) if !is_one_letter(content) => {
                quoted_letters(content).unwrap_or_else(|| self.operator_operand(script))
            }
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
            Expr::Identifier(name) | Expr::Symbol(_, name) if name.is_empty() => "{}".to_owned(),
            Expr::Group(children) if children.is_empty() => "{}".to_owned(),
            Expr::Function(_) | Expr::Symbol(..) => self.piece(base).text,
            Expr::Script { .. } => format!("{{{}}}", self.group(base)),
            _ => self.operand(base),
        };
        if matches!(base, Expr::Symbol(..)) {
            text.truncate(text.trim_end().len());
        }
        if let Some(script) = first {
            text.push_str(&self.script(low, script));
        }
        if let Some(script) = second {
            text.push_str(&self.script(high, script));
        }
        let (lead, trail) = match base {
            Expr::Function(_) => (Lead::Command, Trail::Command),
            Expr::Symbol(_, text) if matches!(text.as_str(), "∑" | "∏" | "⋃" | "⋂" | "∫") => {
                (Lead::Token, Trail::BigScript)
            }
            _ => (Lead::Token, Trail::Command),
        };
        Piece::new(text, lead, trail)
    }

    fn with_limits(
        self,
        mut base: Piece,
        under: &Option<Box<Expr>>,
        over: &Option<Box<Expr>>,
    ) -> Piece {
        // Content without an operator needs braces to be one limit.
        let limit = |content: &Expr| {
            let text = self
                .lone_operator_text(content)
                .unwrap_or_else(|| self.group(content));
            match (text.trim(), content) {
                ("", _) => "{}".to_owned(),
                (text, Expr::Group(children)) if !children.iter().any(has_operator) => {
                    format!("{{{text}}}")
                }
                (text, _) => text.to_owned(),
            }
        };
        if let Some(under) = under {
            base.text.push_str(&format!(" from {}", limit(under)));
        }
        if let Some(over) = over {
            base.text.push_str(&format!(" to {}", limit(over)));
        }
        base.trail = Trail::Limits;
        base
    }

    fn styled(self, style: Style, children: &[Expr]) -> Piece {
        if style == Style::Normal {
            return self.upright(children);
        }
        let is_restyled = !children.is_empty()
            && children.iter().all(|child| {
                matches!(child, Expr::Identifier(text) | Expr::Number(text)
                    if !restyle(style, text).chars().any(|letter| text.contains(letter)))
            });
        let content: Vec<Expr> = match style {
            Style::DoubleStruck
            | Style::Script
            | Style::Fraktur
            | Style::BoldScript
            | Style::BoldFraktur
                if is_restyled =>
            {
                children
                    .iter()
                    .map(|child| match child {
                        Expr::Identifier(text) | Expr::Number(text) => {
                            Expr::Identifier(restyle(style, text))
                        }
                        other => other.clone(),
                    })
                    .collect()
            }
            _ => children.to_vec(),
        };
        let writer = StarMath {
            centers_fractions: false,
            ..self
        };
        let text = writer.sequence(&content);
        let text = if text.chars().count() == 1 {
            text
        } else {
            format!("{{{text}}}")
        };
        match style {
            Style::Monospace => Piece::token(format!("font fixed nitalic {text}")),
            Style::SansSerif => Piece::token(format!("font sans nitalic {text}")),
            Style::BoldItalic => Piece::command(format!("bold {{ital {text}}}")),
            Style::SansSerifItalic => Piece::token(format!("font sans ital {text}")),
            Style::BoldSansSerif => Piece::command(format!("bold {{font sans nitalic {text}}}")),
            Style::SansSerifBoldItalic => Piece::command(format!("bold {{font sans ital {text}}}")),
            // `\boldsymbol` keeps the slant of what is not plain text.
            Style::Bold if !children.iter().all(is_ascii_text) => {
                Piece::command(format!("bold {text}"))
            }
            Style::Bold => Piece::command(format!("bold nitalic {text}")),
            Style::Italic => Piece::command(format!("ital {text}")),
            _ if is_restyled => Piece::command(format!("nitalic {text}")),
            Style::BoldScript | Style::BoldFraktur => Piece::mark(writer.sequence(&content)),
            // An alphabet without these characters becomes a font style.
            Style::DoubleStruck => Piece::command(format!("bold nitalic {text}")),
            Style::Script => Piece::command(format!("ital {text}")),
            _ => Piece::command(format!("bold {text}")),
        }
    }

    /// `\mathrm` and `\mathbf`: letters become a quotation, other text gets a
    /// font command, and formulas stay as they are.
    fn upright(self, children: &[Expr]) -> Piece {
        match children {
            [Expr::Styled(Style::Bold, inner)] => {
                let writer = StarMath {
                    centers_fractions: false,
                    ..self
                };
                let text = writer.sequence(inner);
                let text = if text.chars().count() == 1 {
                    text
                } else {
                    format!("{{{text}}}")
                };
                return Piece::command(format!("bold nitalic {text}"));
            }
            _ if is_one_letter(children) => {
                return Piece::command(format!("nitalic {}", self.sequence(children)));
            }
            _ => {}
        }
        if let Some(quoted) = quoted_letters(children) {
            return Piece::token(quoted);
        }
        if children.iter().all(|child| self.is_tight(child)) {
            let mut text = String::new();
            self.write_tight(children, &mut text, &mut false);
            let text = text.trim();
            return Piece::token(if children.iter().all(is_text) {
                format!("nitalic{{{text}}}")
            } else {
                text.to_owned()
            });
        }
        Piece::token(self.sequence(children).trim())
    }

    /// Text and symbols that upright style writes without spaces.
    fn is_tight(self, expression: &Expr) -> bool {
        let are_tight = |base: &Expr, scripts: [&Option<Box<Expr>>; 2]| {
            self.is_tight(base)
                && scripts
                    .into_iter()
                    .flatten()
                    .all(|script| self.is_tight(script))
        };
        match expression {
            // These may be fences.
            Expr::Symbol(_, text) => !matches!(text.as_str(), "{" | "|" | "∥" | "∣"),
            Expr::Group(children) | Expr::Styled(Style::Normal, children) => {
                children.iter().all(|child| self.is_tight(child))
            }
            Expr::Script { base, sub, sup } => are_tight(base, [sub, sup]),
            Expr::Stacked {
                limits: Limits::Movable,
                base,
                under,
                over,
            } if !self.display => are_tight(base, [under, over]),
            _ => is_text(expression),
        }
    }

    /// Text in an upright formula, with spaces only where parts would join.
    fn write_tight(self, sequence: &[Expr], out: &mut String, is_apart: &mut bool) {
        let mut previous: Option<Piece> = None;
        for (index, expression) in sequence.iter().enumerate() {
            let piece = match expression {
                Expr::Group(children) | Expr::Styled(_, children) => {
                    self.write_tight(children, out, is_apart);
                    previous = None;
                    continue;
                }
                Expr::Script { base, sub, sup }
                | Expr::Stacked {
                    base,
                    under: sub,
                    over: sup,
                    ..
                } => {
                    self.write_tight(std::slice::from_ref(base), out, is_apart);
                    for (mark, script) in [("_", sub), ("^", sup)] {
                        if let Some(script) = script {
                            let mut text = String::new();
                            self.write_tight(script.sequence(), &mut text, &mut false);
                            out.push_str(mark);
                            if is_one_script(script) {
                                out.push_str(text.trim_end());
                            } else {
                                out.push_str(&format!("{{{}}}", text.trim_end()));
                            }
                        }
                    }
                    *is_apart = true;
                    previous = None;
                    continue;
                }
                _ => self.piece(expression),
            };
            let continues = piece
                .text
                .starts_with(|first: char| first.is_alphanumeric() || first == '%');
            let is_prefix = piece.lead == Lead::Prefix;
            if !out.is_empty()
                && !out.ends_with(' ')
                && (*is_apart && continues
                    || is_prefix && out.ends_with(char::is_alphanumeric)
                    || piece.lead == Lead::Gap
                    || previous.as_ref().is_some_and(|previous| {
                        previous.lead == Lead::Prefix && piece.lead == Lead::Open
                            || joins_names(previous, &piece)
                    }))
            {
                out.push(' ');
            }
            out.push_str(&piece.text);
            let is_sign = piece.text == "-"
                && !index.checked_sub(1).is_some_and(|before| {
                    !matches!(
                        sequence[before],
                        Expr::Symbol(
                            Class::Binary | Class::Relation | Class::Punctuation | Class::Open,
                            _
                        )
                    )
                });
            *is_apart = is_sign
                || is_prefix
                || matches!(piece.trail, Trail::Greek)
                || piece.lead == Lead::Gap;
            previous = Some(piece);
        }
    }

    fn array(self, array: &Array) -> Piece {
        // Centered cells are the default.
        let is_centered = array
            .columns
            .iter()
            .all(|alignment| *alignment == ColumnAlignment::Center);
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
                        let column = array.columns.get(index);
                        let alignment = match column {
                            _ if is_centered => "",
                            Some(ColumnAlignment::Left) => "alignl ",
                            Some(ColumnAlignment::Right) => "alignr ",
                            Some(ColumnAlignment::Center) => "alignc ",
                            // Cells past the given columns are centered.
                            None => "alignc ",
                        };
                        let writer = StarMath {
                            centers_fractions: matches!(
                                column,
                                Some(ColumnAlignment::Left | ColumnAlignment::Right)
                            ),
                            ..self
                        };
                        let content = writer.sequence(cell);
                        let content = content.trim();
                        let content = if content.is_empty() { "{}" } else { content };
                        format!("{alignment}{content}")
                    })
                    .collect();
                cells.join(" # ")
            })
            .collect();
        Piece::new(
            format!("matrix {{ {} }}", rows.join(" ## ")),
            Lead::Matrix,
            Trail::Mark,
        )
    }

    fn piece(self, expression: &Expr) -> Piece {
        let unsupported = || {
            self.unsupported.set(true);
            Piece::mark("")
        };
        match expression {
            Expr::Number(text) => Piece::token(text),
            Expr::Identifier(text) => named_symbol(text).unwrap_or_else(|| Piece::token(text)),
            // A letter or a name after `\mathop` or the like.
            Expr::Symbol(_, text) if text.contains(|next: char| next.is_ascii_alphabetic()) => {
                self.piece(&Expr::Text(Style::Normal, text.clone()))
            }
            Expr::Symbol(_, text)
                if !text.is_empty() && text.chars().all(|next| matches!(next, 'Α'..='ω')) =>
            {
                Piece::token(text)
            }
            Expr::Symbol(class, text) => symbol(*class, text),
            Expr::Function(text) if BUILT_IN_FUNCTIONS.contains(&text.as_str()) => {
                Piece::command(text)
            }
            Expr::Function(text)
                if text
                    .chars()
                    .all(|next| next.is_alphabetic() && !next.is_numeric()) =>
            {
                Piece::command(format!("func {text}"))
            }
            Expr::Function(text) => Piece::command(format!("func \"{text}\"")),
            Expr::Space(thousandths) => match thousandths {
                ..=0 => Piece::mark(""),
                1..=950 => Piece::new(" ", Lead::Mark, Trail::Bare),
                951..=1999 => Piece::new("~", Lead::Gap, Trail::Operator),
                _ => Piece::new("~~", Lead::Gap, Trail::Operator),
            },
            Expr::Group(children) if children.is_empty() => Piece::mark("{}"),
            Expr::Group(children) => Piece::mark(format!("{{{}}}", self.sequence(children))),
            Expr::Delimited(open, content, close) => self.fenced(open, content, close, &[]),
            Expr::Middle(text) => Piece::operator(if text == "|" { "mline" } else { text }),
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
                    self.with_limits(Piece::new(name, Lead::Gap, Trail::Command), under, over)
                }
                (Expr::Symbol(Class::Operator, name), Some(_), _)
                    if matches!(name.as_str(), "∐" | "⋁" | "⋀" | "⨆") =>
                {
                    Piece::mark(self.scripted(base, ["_", "^"], under, over).text)
                }
                // Only some operators take limits. An arrow as an operator has
                // them above and below, and others have scripts.
                (Expr::Symbol(Class::Operator, name), _, _)
                    if name.chars().all(|arrow| STRETCHY.contains(arrow)) =>
                {
                    let mut text = self.piece(base).text.trim_end().to_owned();
                    if let Some(under) = under {
                        text.push_str(&format!(" csub {}", self.braced(under, &self.group(under))));
                    }
                    if let Some(over) = over {
                        text.push_str(&format!(" csup {}", self.braced(over, &self.group(over))));
                    }
                    Piece::new(text, Lead::Gap, Trail::Minus)
                }
                (Expr::Symbol(Class::Operator, name), Some(_), _)
                    if !matches!(name.as_str(), "∑" | "∏" | "∫" | "∭" | "∯" | "⋃" | "⋂") =>
                {
                    Piece::mark(self.scripted(base, ["_", "^"], under, over).text)
                }
                (Expr::Symbol(Class::Operator, _), _, _) => {
                    let base = match self.piece(base) {
                        Piece { text, .. } if text == "∏" => Piece::mark("prod"),
                        Piece { text, .. } if text == "⋃" => Piece::mark("oper ∪"),
                        Piece { text, .. } if text == "⋂" => Piece::mark("oper ∩"),
                        Piece { text, .. } if matches!(text.trim(), "∭" | "∯") => {
                            Piece::mark("iiint")
                        }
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
                            Piece::mark(self.scripted(base, ["_", "^"], under, over).text)
                        } else {
                            unsupported()
                        };
                    }
                    if let Some(under) = under {
                        text.push_str(&format!(" csub {}", self.braced(under, &self.group(under))));
                    }
                    if let Some(over) = over {
                        text.push_str(&format!(" csup {}", self.braced(over, &self.group(over))));
                    }
                    Piece::new(text, Lead::Gap, Trail::Minus)
                }
                (base, Some(mark), None) if matches!(mark.as_ref(), Expr::Symbol(_, text) if text == "⏝") => {
                    self.scripted(base, ["_", "^"], under, over)
                }
                // An arrow over a letter is a vector.
                (base, None, Some(mark))
                    if matches!(mark.as_ref(), Expr::Symbol(_, arrow) if arrow == "→")
                        && !matches!(base, Expr::Symbol(..) | Expr::Stacked { .. }) =>
                {
                    let text = format!("vec {}", self.operand(base));
                    Piece::new(text, Lead::Prefix, Trail::Accent)
                }
                (
                    Expr::Stacked {
                        limits: Limits::Fixed,
                        base: relation,
                        under: None,
                        ..
                    },
                    Some(under),
                    None,
                ) if matches!(relation.as_ref(), Expr::Symbol(Class::Relation, _)) => Piece::mark(
                    format!("{{{}}}{}", self.piece(base).text, self.script("_", under)),
                ),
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
                (base, Some(_), None) if !matches!(base, Expr::Stacked { .. }) => {
                    Piece::mark(self.scripted(base, ["_", "^"], under, over).text)
                }
                _ => unsupported(),
            },
            Expr::Accent { mark, base, .. } => {
                let command = match mark.as_str() {
                    "\u{302}" => "hat",
                    "\u{303}" => "tilde",
                    "\u{203e}" | super::OVERBAR => "bar",
                    "\u{307}" => "dot",
                    "\u{308}" => "ddot",
                    "\u{30c}" => "check",
                    "\u{306}" => "breve",
                    "→" => "vec",
                    "¯" => "overline",
                    "_" => "underline",
                    "⏞" | "⎴" => return self.brace(base, "overbrace", None),
                    "⏟" | "⎵" => return self.brace(base, "underbrace", None),
                    _ => return unsupported(),
                };
                let base = self
                    .lone_operator_text(base)
                    .unwrap_or_else(|| self.operand(base));
                let text = format!("{command} {base}");
                if command == "underline" {
                    Piece::mark(text)
                } else {
                    Piece::new(text, Lead::Prefix, Trail::Accent)
                }
            }
            Expr::Fraction(FractionKind::NoLine, numerator, denominator) => {
                let align = if self.centers_fractions {
                    "alignc "
                } else {
                    ""
                };
                let part = |part: &Expr| match part {
                    Expr::Symbol(..) => self
                        .completed_operator(part)
                        .unwrap_or_else(|| self.group(part).trim().to_owned()),
                    _ => self.group(part),
                };
                Piece::mark(format!(
                    "binom{{{align}{}}}{{{align}{}}}",
                    part(numerator),
                    part(denominator)
                ))
            }
            Expr::Fraction(kind, numerator, denominator) => {
                let small = match kind {
                    FractionKind::Display => false,
                    FractionKind::Text => true,
                    _ => !self.display,
                };
                Piece::new(
                    format!(
                        "{}{{{} over {}}}",
                        if small { "size*0.7 " } else { "" },
                        self.fraction_part(numerator),
                        self.fraction_part(denominator)
                    ),
                    Lead::Fraction,
                    Trail::Mark,
                )
            }
            Expr::Root(None, radicand) => {
                let text = format!("sqrt {}", self.root_content(radicand));
                Piece::new(text, Lead::Root, Trail::Mark)
            }
            Expr::Root(Some(index), radicand) => Piece::new(
                format!(
                    "nroot {} {}",
                    self.braced(index, &self.group(index)),
                    self.root_content(radicand)
                ),
                Lead::Root,
                Trail::Mark,
            ),
            Expr::Scaled(_, inner) => match inner.as_ref() {
                Expr::Symbol(_, text) if text == "|" => Piece::mark("mline"),
                Expr::Symbol(class @ (Class::Open | Class::Close), text)
                    if named_symbol(text).is_none() =>
                {
                    Piece::mark(symbol(*class, text).text)
                }
                inner => self.piece(inner),
            },
            Expr::Array(array) => self.array(array),
            Expr::Text(style, text) => {
                let quoted = format!("\"{}\"", text.replace('"', "\\\""));
                let text = match style {
                    Style::Bold | Style::BoldItalic => format!("bold {{{quoted}}}"),
                    Style::Italic if text.chars().count() == 1 => format!("ital {text}"),
                    Style::Italic => format!("ital {{{text}}}"),
                    Style::Monospace => format!("font fixed {quoted}"),
                    Style::SansSerif => format!("font sans {quoted}"),
                    _ => return Piece::mark(quoted),
                };
                Piece::new(text, Lead::Gap, Trail::Mark)
            }
            Expr::Styled(style, children) => self.styled(*style, children),
            Expr::Phantom(inner) => Piece::mark(format!("phantom {}", self.operand(inner))),
            Expr::Boxed(_) | Expr::Struck(Strike::Up | Strike::Down | Strike::Cross, _) => {
                unsupported()
            }
        }
    }

    fn with_side_script(self, base: Piece, command: &str, script: Option<&Expr>) -> Piece {
        match script {
            Some(script) => Piece::mark(format!(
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
        Piece::mark(format!("{{{} {command} {label}}}", bare(base)))
    }
}

fn has_operator(expression: &Expr) -> bool {
    match expression {
        Expr::Symbol(class, _) => class.is_spaced(),
        Expr::Group(children) => children.iter().any(has_operator),
        _ => false,
    }
}

fn is_one_letter(sequence: &[Expr]) -> bool {
    let [Expr::Identifier(name)] = sequence else {
        return false;
    };
    let mut characters = name.chars();
    characters.next().is_some_and(char::is_alphabetic) && characters.next().is_none()
}

/// Letters and signs that a quotation can hold.
fn quoted_letters(sequence: &[Expr]) -> Option<String> {
    let mut text = String::new();
    letters(sequence, &mut text).then(|| format!("\"{}\"", text.replace('"', "\\\"")))
}

fn letters(sequence: &[Expr], out: &mut String) -> bool {
    sequence.iter().all(|expression| {
        match expression {
            Expr::Number(text) | Expr::Identifier(text) | Expr::Text(Style::Normal, text) => {
                out.push_str(text);
            }
            Expr::Symbol(_, text) if is_text_symbol(text) => out.push_str(text),
            Expr::Space(..=0) => {}
            Expr::Space(1..=1999) => out.push(' '),
            Expr::Space(_) => out.push_str("  "),
            Expr::Group(children) | Expr::Styled(Style::Normal, children) => {
                return letters(children, out);
            }
            _ => return false,
        }
        true
    })
}

fn is_text_symbol(text: &str) -> bool {
    matches!(
        text,
        "+" | "−" | "=" | "/" | ":" | ";" | "," | "." | "(" | ")" | "[" | "]" | "_" | "′"
    )
}

/// Letters and signs, also with scripts.
fn is_text(expression: &Expr) -> bool {
    match expression {
        Expr::Number(_) | Expr::Identifier(_) | Expr::Space(_) => true,
        Expr::Text(_, _) => true,
        Expr::Symbol(_, text) => is_text_symbol(text),
        Expr::Group(children) | Expr::Styled(Style::Normal, children) => {
            children.iter().all(is_text)
        }
        Expr::Script { base, sub, sup } => {
            is_text(base)
                && [sub, sup]
                    .into_iter()
                    .flatten()
                    .all(|script| is_text(script))
        }
        _ => false,
    }
}

/// Text whose letters are all in ASCII.
fn is_ascii_text(expression: &Expr) -> bool {
    match expression {
        Expr::Identifier(text) => text.is_ascii() || text == "′",
        Expr::Group(children) | Expr::Styled(Style::Normal, children) => {
            children.iter().all(is_ascii_text)
        }
        Expr::Script { base, sub, sup } => {
            is_ascii_text(base)
                && [sub, sup]
                    .into_iter()
                    .flatten()
                    .all(|script| is_ascii_text(script))
        }
        _ => is_text(expression),
    }
}

/// Whether StarMath reads all of an upright script without braces. Pandoc
/// leaves them out always, so that `x_{a-1}` becomes `x_a-1`.
fn is_one_script(script: &Expr) -> bool {
    let is_letter = |child: &Expr| matches!(child, Expr::Identifier(name) if name.is_ascii());
    let is_number = |child: &Expr| matches!(child, Expr::Number(_));
    match script.sequence() {
        [] | [Expr::Script { .. } | Expr::Group(_)] => false,
        [_] => true,
        [Expr::Symbol(_, sign), rest @ ..] if matches!(sign.as_str(), "+" | "−") => {
            rest.iter().all(is_letter) || matches!(rest, [Expr::Number(_)])
        }
        [Expr::Symbol(_, open), content, Expr::Symbol(_, close)] if open == "(" && close == ")" => {
            is_letter(content) || is_number(content)
        }
        // A decimal comma.
        [Expr::Number(_), Expr::Symbol(_, comma), Expr::Number(_)] => comma == ",",
        sequence => sequence
            .iter()
            .all(|child| is_letter(child) || is_number(child)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tex;

    fn starmath(source: &str) -> String {
        super::render(&tex::parse(source).unwrap(), false)
    }

    #[test]
    fn names_stay_apart_where_the_joined_text_is_another_name() {
        for (source, text) in [
            (r"p\lor\neg q", "p or neg q"),
            (r"\sum_i\int x", "sum_i int x"),
            (r"G\frac{a}{b}", "G size*0.7 {a over b}"),
            (r"\infty x", "infinity x"),
            (r"\mathrm{a\cdot b}", "a cdot b"),
        ] {
            assert_eq!(starmath(source), text, "{source}");
        }
    }

    #[test]
    fn text_that_reads_alike_is_joined_as_in_pandoc() {
        for (source, text) in [
            (r"\frac12\sin x", "size*0.7 {1 over 2}sin x"),
            (r"\int_0^1\sum x", "int_0^1sum x"),
            (r"x_1\frac12", "x_1size*0.7 {1 over 2}"),
            (r"(x-\mu)^2", "(x - %imu )^2"),
            (r"(x-\mu)", "(x - %imu)"),
            (r"-\infty", "-infinity"),
            (r"\sqrt{n!}", "sqrt {n ! }"),
            (r"|a|-b", "left lline a right rline- b"),
            (r"|a|+b", "left lline a right rline + b"),
            (r"\left|a\right|-b", "left lline a right rline - b"),
        ] {
            assert_eq!(starmath(source), text, "{source}");
        }
    }

    #[test]
    fn upright_scripts_have_braces_only_where_they_would_be_cut() {
        for (source, text) in [
            (r"\mathrm{m/s}", "\"m/s\""),
            (r"\mathrm{ms^{-2}}", "nitalic{ms^- 2}"),
            (r"\mathrm{x_{n-1}}", "nitalic{x_{n-1}}"),
            (r"\mathrm{SO_4^{2-}}", "nitalic{SO_4^{2-}}"),
            (r"\mathrm{\sin x}", "sin x"),
        ] {
            assert_eq!(starmath(source), text, "{source}");
        }
    }

    #[test]
    fn a_formula_with_a_part_that_starmath_lacks_stays_tex() {
        assert_eq!(starmath(r"\boxed{x}+\mu"), r"\boxed{x} + \mu");
    }
}
