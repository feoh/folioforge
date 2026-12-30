//! Math conversions built on one expression tree: TeX to MathML, document
//! inlines and StarMath, and MathML to TeX. Output shapes follow Pandoc 3.14.
//!
//! Every converter returns an error for input it cannot represent, so callers
//! can fall back to showing the TeX source.
mod classes;
mod eqn;
mod inlines;
mod mathml;
mod mathml_reader;
mod omml;
mod starmath;
mod symbols;
mod tex;
mod tex_writer;
mod text_commands;
pub(crate) mod typst;
mod typst_names;
mod typst_reader;

pub(crate) use eqn::tex_to_eqn;
pub use mathml_reader::{MathmlNode, mathml_to_tex};
pub(crate) use typst_reader::content_to_tex;

use folio_core::model::{Inline, MathType};

/// Nesting limit for expressions read from TeX or MathML.
const MAX_DEPTH: usize = 128;
const MAX_SOURCE_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Class {
    Ordinary,
    /// Takes no surrounding space, unlike a relation, but is an operator.
    Operator,
    Binary,
    Relation,
    Punctuation,
    Open,
    Close,
}

impl Class {
    fn is_spaced(self) -> bool {
        matches!(self, Self::Binary | Self::Relation)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Style {
    Normal,
    Bold,
    Italic,
    BoldItalic,
    Monospace,
    SansSerif,
    DoubleStruck,
    Script,
    Fraktur,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FractionKind {
    Normal,
    Display,
    Text,
    NoLine,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Strike {
    Up,
    Down,
    Cross,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ColumnAlignment {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
struct Array {
    columns: Vec<ColumnAlignment>,
    /// Alternating right and left columns that meet without a gap.
    aligned: bool,
    rows: Vec<Vec<Vec<Expr>>>,
}

/// Placement of scripts written above or below their base.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Limits {
    /// Always above and below.
    Fixed,
    /// Above and below in display style, beside the base in inline style.
    Movable,
}

#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Number(String),
    Identifier(String),
    Function(String),
    Symbol(Class, String),
    /// Horizontal space in thousandths of an em.
    Space(i32),
    Group(Vec<Expr>),
    /// Delimiters that grow with their content; an empty one is invisible.
    Delimited(String, Vec<Expr>, String),
    Middle(String),
    Script {
        base: Box<Expr>,
        sub: Option<Box<Expr>>,
        sup: Option<Box<Expr>>,
    },
    Stacked {
        limits: Limits,
        base: Box<Expr>,
        under: Option<Box<Expr>>,
        over: Option<Box<Expr>>,
    },
    Accent {
        above: bool,
        mark: String,
        base: Box<Expr>,
    },
    Fraction(FractionKind, Box<Expr>, Box<Expr>),
    Root(Option<Box<Expr>>, Box<Expr>),
    /// A symbol enlarged to a percentage of its size.
    Scaled(u16, Box<Expr>),
    Array(Array),
    Text(Style, String),
    Styled(Style, Vec<Expr>),
    Boxed(Box<Expr>),
    Phantom(Box<Expr>),
    Struck(Strike, Box<Expr>),
}

impl Expr {
    /// One expression for a sequence: the element itself, or a group.
    fn from_sequence(mut sequence: Vec<Expr>) -> Self {
        if sequence.len() == 1 {
            sequence.remove(0)
        } else {
            Self::Group(sequence)
        }
    }

    fn sequence(&self) -> &[Expr] {
        match self {
            Self::Group(children) => children,
            single => std::slice::from_ref(single),
        }
    }
}

/// Render TeX as inlines, or fail when the expression needs two-dimensional
/// layout.
pub fn tex_to_inlines(source: &str) -> Result<Vec<Inline>, String> {
    inlines::render(&tex::parse(source)?)
}

/// Render TeX as a MathML `math` element without an annotation.
pub fn tex_to_mathml(source: &str, kind: MathType) -> Result<String, String> {
    Ok(mathml::document(&tex::parse(source)?, kind, None))
}

/// Render TeX as a MathML `math` element that carries its source as an
/// annotation, the form HTML output uses.
pub fn tex_to_annotated_mathml(source: &str, kind: MathType) -> Result<String, String> {
    Ok(mathml::document(
        &tex::parse(source)?,
        kind,
        Some(("application/x-tex", source)),
    ))
}

/// Render TeX as an `m:oMath` element, in an `m:oMathPara` when displayed. The
/// caller declares the `m` prefix.
pub fn tex_to_omml(source: &str, kind: MathType) -> Result<String, String> {
    Ok(omml::document(&tex::parse(source)?, kind))
}

/// Render TeX as the MathML formula object OpenDocument packages embed, whose
/// annotation carries StarMath followed by the TeX source in a comment.
pub fn tex_to_formula_object(source: &str, kind: MathType) -> Result<String, String> {
    let expression = tex::parse(source)?;
    let starmath = starmath::render(&expression, kind == MathType::DisplayMath);
    let empty_source = source.is_empty();
    let source = source.strip_suffix('\n').unwrap_or(source);
    let source = source.replace('\n', "\n%% ");
    let annotation = if empty_source {
        format!("{starmath}\n%% TeX:")
    } else {
        format!("{starmath}\n%% TeX: {source}")
    };
    Ok(mathml::document(
        &expression,
        kind,
        Some(("StarMath 5.0", &annotation)),
    ))
}

/// Whether Pandoc recognizes an environment as math inside a paragraph.
pub(crate) fn is_math_environment(name: &str) -> bool {
    matches!(
        name.strip_suffix('*').unwrap_or(name),
        "align"
            | "alignat"
            | "darray"
            | "dgroup"
            | "displaymath"
            | "dmath"
            | "eqnarray"
            | "equation"
            | "flalign"
            | "gather"
            | "math"
            | "multline"
            | "subequations"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(inlines: &[Inline]) -> String {
        inlines
            .iter()
            .map(|inline| match inline {
                Inline::Str(text) => text.clone(),
                Inline::Emph(children) => format!("*{}*", text(children)),
                Inline::Strong(children) => format!("**{}**", text(children)),
                Inline::Subscript(children) => format!("_{{{}}}", text(children)),
                Inline::Superscript(children) => format!("^{{{}}}", text(children)),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn mathml(source: &str, kind: MathType) -> String {
        let output = tex_to_mathml(source, kind).unwrap();
        let start = output.find('>').unwrap() + 1;
        output[start..output.len() - "</math>".len()].to_owned()
    }

    #[test]
    fn nested_optional_arguments_stop_at_the_nesting_limit() {
        let nested = |depth| r"\sqrt[".repeat(depth) + &"]{x}".repeat(depth);
        assert!(tex_to_mathml(&nested(40), MathType::InlineMath).is_ok());
        assert!(tex_to_mathml(&nested(2_000), MathType::InlineMath).is_err());
    }

    /// Pandoc takes exponential time on this input, so it is no reference here.
    #[test]
    fn unclosed_norms_do_not_multiply_the_work() {
        let start = std::time::Instant::now();
        for depth in [1, 4, 26, 2_000] {
            let source = format!("{} x", r"\lVert".repeat(depth));
            assert!(tex_to_mathml(&source, MathType::InlineMath).is_ok());
            assert!(tex_to_mathml(&format!("{{{source}}}"), MathType::InlineMath).is_ok());
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
    }

    #[test]
    fn deeply_nested_office_math_does_not_exhaust_the_stack() {
        for depth in [2, 9_000] {
            let fences = format!("{}x{}", r"\big(".repeat(depth), r"\big)".repeat(depth));
            let sums = format!("{}x", r"\sum_i ".repeat(depth));
            for source in [fences, sums] {
                let output = tex_to_omml(&source, MathType::InlineMath).unwrap();
                assert!(output.contains("<m:t>x</m:t>"));
            }
        }
    }

    // Expected values were observed with pinned Pandoc 3.14.
    #[test]
    fn inlines_space_operators_by_class() {
        for (source, expected) in [
            ("y=1", "*y*\u{2004}=\u{2004}1"),
            ("-a+b", "−*a*\u{2005}+\u{2005}*b*"),
            ("x_{ij}^2", "*x*_{*i**j*}^{2}"),
            (r"\sin x", "sin\u{2006}*x*"),
            (r"\mathbf{v}, w", "**v**,\u{2006}*w*"),
        ] {
            assert_eq!(text(&tex_to_inlines(source).unwrap()), expected, "{source}");
        }
        for source in [r"\frac{a}{b}", r"\sum_i^n x", r"\unknown", "x^", "{a"] {
            assert!(tex_to_inlines(source).is_err(), "{source}");
        }
    }

    #[test]
    fn mathml_moves_limits_only_in_display_style() {
        assert_eq!(
            mathml(r"\sum_i x", MathType::InlineMath),
            "<mrow><msub><mo>∑</mo><mi>i</mi></msub><mi>x</mi></mrow>"
        );
        assert_eq!(
            mathml(r"\sum_i x", MathType::DisplayMath),
            "<mrow><munder><mo>∑</mo><mi>i</mi></munder><mi>x</mi></mrow>"
        );
        assert_eq!(
            mathml(r"\text{a<b}", MathType::InlineMath),
            "<mtext mathvariant=\"normal\">a&lt;b</mtext>"
        );
    }

    #[test]
    fn hostile_tex_is_bounded() {
        assert!(tex_to_inlines(&"{".repeat(100_000)).is_err());
        assert!(tex_to_inlines(&"x^".repeat(100_000)).is_err());
        assert!(tex_to_inlines(&"\\sqrt".repeat(100_000)).is_err());
        assert!(tex_to_inlines(r"\newcommand{\a}{\a\a}\a").is_err());
    }

    #[test]
    fn mathml_reads_back_as_tex() {
        let leaf = |name: &str, text: &str| MathmlNode {
            name: name.into(),
            text: text.into(),
            ..MathmlNode::default()
        };
        let node = |name: &str, children: Vec<MathmlNode>| MathmlNode {
            name: name.into(),
            children,
            ..MathmlNode::default()
        };
        let math = node(
            "math",
            vec![
                node("msup", vec![leaf("mi", "x"), leaf("mn", "2")]),
                leaf("mo", "≤"),
                node("mfrac", vec![leaf("mn", "1"), leaf("mi", "α")]),
            ],
        );
        assert_eq!(
            mathml_to_tex(&math).unwrap(),
            r"x^{2} \leq \frac{1}{\alpha}"
        );
    }
}
