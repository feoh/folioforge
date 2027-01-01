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
mod unicode_math;

pub(crate) use eqn::tex_to_eqn;
pub use mathml_reader::{MathmlNode, mathml_to_tex};
pub(crate) use typst_reader::content_to_tex;

use folio_core::model::{Inline, MathType};

/// Nesting limit for expressions read from TeX or MathML.
const MAX_DEPTH: usize = 128;
const MAX_SOURCE_BYTES: usize = 1024 * 1024;

/// The sign of a product or a power of ten in a `siunitx` number. It carries
/// its own space.
const TIMES: &str = "\u{a0}×\u{a0}";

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
    BoldScript,
    BoldFraktur,
    BoldSansSerif,
    SansSerifItalic,
    SansSerifBoldItalic,
}

/// The mark of `\overbar`. It is written as `¯`, like that of `\overline`, but it
/// is an accent and no line. No document can hold this private character as a
/// mark of its own and mean something else.
const OVERBAR: &str = "\u{f8fe}";

/// The character that shows a mark.
fn shown_mark(mark: &str) -> &str {
    if mark == OVERBAR { "¯" } else { mark }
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
    // These have no form with a star.
    matches!(name, "displaymath" | "math" | "subequations")
        || matches!(
            name.strip_suffix('*').unwrap_or(name),
            "align"
                | "alignat"
                | "darray"
                | "dgroup"
                | "dmath"
                | "eqnarray"
                | "equation"
                | "flalign"
                | "gather"
                | "multline"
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
    fn siunitx_quantities_are_numbers_and_upright_units() {
        let read = |source| text(&tex_to_inlines(source).unwrap());
        assert_eq!(read(r"\num{-1.23(4)}"), "−1.23\u{a0}±\u{a0}0.04");
        assert_eq!(read(r"\num{1.234(100)}"), "1.234\u{a0}±\u{a0}.1");
        assert_eq!(read(r"\num{2e-3}"), "2\u{2004}\u{a0}×\u{a0}\u{2004}10^{−3}");
        assert_eq!(read(r"\ang[a=b]{1;;3}"), "1°3″");
        assert_eq!(read(r"\numlist{1;2;3}"), "1, 2, & 3");
        assert_eq!(read(r"\si{\square\kilo\m\cubed\per s}"), "k^{2}m^{3}/*s*");
        assert_eq!(read(r"\si{\square\square a}"), "▫▫*a*");
        // Pandoc raises the index of a constant.
        assert_eq!(read(r"\si{\clight}"), "*c*^{0}");
        assert_eq!(read(r"\SIrange{1}{2}\m"), "1\u{a0}m–2\u{a0}m");
        for source in [
            r"\m",
            r"\num{a}",
            r"\num{- 1}",
            r"\num 3",
            r"\si{{\m}}",
            r"\si{\mathrm{\m}}",
            r"\si{\cubic}",
            r"\numrange{1}[]{2}",
        ] {
            assert!(tex_to_inlines(source).is_err(), "{source}");
        }
    }

    #[test]
    fn siunitx_commands_take_linear_time() {
        let limit = std::time::Duration::from_secs(10);
        for (unit, is_formula) in [
            (r"\SIrange{1}{2}{", false),
            (r"\num[", false),
            (r"\sqrt[", false),
            (r"\si{", false),
            (r"\si{\square", false),
            (r"\SI{1}\square", true),
            (r"\num{1e3x2}", true),
        ] {
            crate::linear_time::assert_linear(unit, 10_000, limit, |size| {
                assert_eq!(tex_to_inlines(&unit.repeat(size)).is_ok(), is_formula);
            });
        }
        crate::linear_time::assert_linear(r"\square", 10_000, limit, |size| {
            let squares = r"\square".repeat(size);
            let symbols = tex_to_inlines(&format!(r"\si{{{squares}}}"));
            assert_eq!(symbols.unwrap().len(), size);
            // That many powers would nest too deep.
            assert!(tex_to_inlines(&format!(r"\si{{{squares}\m}}")).is_err());
        });
        // A range writes its unit twice, so one in another would double it.
        let ranges = r"\SIrange{1}{2}{".repeat(100) + &"}".repeat(100);
        assert!(tex_to_inlines(&ranges).is_err());
    }

    /// The text is that of Pandoc 3.14.
    #[test]
    fn what_follows_a_macro_is_read_once() {
        for (macros, formula, expected) in [
            (r"\newcommand{\a}{xyz}", r"\text{$\a$ tail}", "xyz tail"),
            (
                r"\newcommand{\a}{xyz}",
                r"\text{$b \a c$ and $\a$ tail} \a",
                "bxyzc and xyz tailxyz",
            ),
            (
                r"\newcommand{\a}[1]{(#1)}",
                r"\text{x $\a{b}$ y} \a c d",
                "x (b) y(c)d",
            ),
            (
                r"\newcommand{\a}{\text{p $q$ r}}",
                r"\text{x $\a$ y} z",
                "x p q r yz",
            ),
            // These are read again, because nothing closes the bar.
            (r"\newcommand{\a}[1]{(#1)}", r"\lVert \a{b} c", "∥(b)c"),
            (r"\newcommand{\a}{x}", r"\lVert \a{b} \lVert \a c", "∥xb∥xc"),
            (r"\newcommand{\a}{\displaystyle}", r"\lVert{}\a", "∥"),
            (r"\newcommand{\a}{\displaystyle}", r"\lVert{}\a x", "∥x"),
            (
                r"\newcommand{\a}{\lVert yyyyyyyyyy}",
                r"\lVert \lVert x \rVert \a",
                "∥‖x‖∥yyyyyyyyyy",
            ),
            (r"\newcommand{\a}{x}", r"\'\a b", "xb"),
            // A comment in a formula hides the brace, but not one in the text.
            ("", "\\text{a $b % }$\nc$ d} e", "a bc de"),
            ("", r"\text{a % } b", "a % b"),
            ("", r"\text{$\text{$a$ in}$ out}", "a in out"),
        ] {
            let source = format!("{macros}{formula}");
            let inlines = tex_to_inlines(&source).unwrap_or_else(|error| panic!("{error}"));
            assert_eq!(text(&inlines).replace('*', ""), expected, "{source}");
        }
    }

    /// The text is that of Pandoc 3.14, apart from what it loses or refuses.
    #[test]
    fn formulas_that_only_pandoc_read_are_converted() {
        for (source, expected) in [
            (r"\operatorname x_1", "x_{1}"),
            (r"\operatorname\log\sin", "logsin"),
            (r"\operatorname\sqrt x", "√x"),
            (r"\operatorname{\mathbf{ab}\alpha}", "𝐚𝐛α"),
            (r"\mathop+", "+"),
            (r"\mathop{\text{ab}}", "ab"),
            (r"\text{a \(b\) c\[d\]}", "a b cd"),
            (r"\text\ss\text\'e\text\%", "ßé%"),
            (r"\not(", "(\u{338}"),
            (r"\newcommand{\a}{xyz}\text{\a tail}", "xyztail"),
            ("\\newcommand{\\a}{x % }\ny}\\a", "xy"),
            (r"\newcommand{\a}[2][z]{x#1#2}\a b\a[q]{c}", "xzbxqc"),
            (r"\DeclareMathOperator{\a}{xy}\a", "xy"),
            (r"\newenvironment{e}{(}{)}\begin{e}x\end{e}", "(x)"),
            // Two macros form no pair, as Pandoc puts each in braces.
            (
                r"\newcommand{\a}{\lVert}\newcommand{\b}{\rVert}\a x\b",
                "∥x∥",
            ),
            // Pandoc converts this to nothing.
            (r"\mathop{x^2}", "x^{2}"),
            // Pandoc refuses these.
            (r"\mathbf\text{a}", "a"),
            (r"\color{red}\mathrm{a}", "a"),
            (r"\newcommand{\a}{5\%}\a", "5%"),
            (r"x\newcommand{\a}{y}\a", "xy"),
        ] {
            let inlines =
                tex_to_inlines(source).unwrap_or_else(|error| panic!("{source}: {error}"));
            let output = text(&inlines).replace(['*', '\u{2006}'], "");
            assert_eq!(output, expected, "{source}");
        }
    }

    /// Pandoc refuses these, and they were not read before Folioforge took the
    /// forms in them over from Pandoc.
    #[test]
    fn new_forms_are_read_only_where_pandoc_reads_them() {
        for source in [
            r"\operatorname\rVert",
            r"\operatorname\sqrt$",
            r"\operatorname\lVert x",
            r#"\operatorname\"["#,
            "\\operatorname[%c\nx",
            r"\operatorname a\label{x}y",
            "\\operatornameé",
            "\\not[\\noté",
            r"\mathop\operatorname{x}",
            r"\text{\( a\)}",
        ] {
            assert!(tex_to_inlines(source).is_err(), "{source}");
        }
        // A letter after a command that is known ends it, as in LaTeX.
        assert_eq!(text(&tex_to_inlines("\\alphaé").unwrap()), "*α**é*");
    }

    #[test]
    fn nested_optional_arguments_stop_at_the_nesting_limit() {
        let nested = |depth| r"\sqrt[".repeat(depth) + &"]{x}".repeat(depth);
        assert!(tex_to_mathml(&nested(40), MathType::InlineMath).is_ok());
        assert!(tex_to_mathml(&nested(2_000), MathType::InlineMath).is_err());
    }

    #[test]
    fn a_product_sign_with_its_own_space_is_one_operator() {
        let office = tex_to_omml(r"\num{1x2}", MathType::InlineMath).unwrap();
        let sign = "<m:r><m:rPr><m:sty m:val=\"p\" /></m:rPr><m:t>\u{a0}×\u{a0}</m:t></m:r>";
        assert!(
            office.contains(&format!(
                "<m:box><m:boxPr><m:opEmu m:val=\"on\" /></m:boxPr><m:e>{sign}</m:e></m:box>"
            )),
            "{office}"
        );
        let starmath = |source| {
            let object = tex_to_formula_object(source, MathType::InlineMath).unwrap();
            let start = object.find("5.0\">").unwrap() + 5;
            object[start..object.find("\n%%").unwrap()].to_owned()
        };
        assert_eq!(starmath(r"\num{1x2}"), "1\u{a0}×\u{a0}2");
        assert_eq!(starmath(r"\num{x}"), "{} × {}");
        assert_eq!(starmath(r"\num{x}^2"), "×^2");
        assert_eq!(
            starmath(r"\frac{\num{x}}{2}"),
            "size*0.7 {{{} × {}} over 2}"
        );
    }

    #[test]
    fn a_quantity_without_a_unit_is_no_row_of_its_own() {
        assert_eq!(
            mathml(r"\SI{3}m", MathType::InlineMath),
            "<mrow><mn>3</mn><mi>m</mi></mrow>"
        );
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

    #[test]
    fn mathml_operators_of_several_characters_are_names_but_for_a_few() {
        let tex = |name: &str, text: &str| {
            mathml_to_tex(&MathmlNode {
                name: "math".into(),
                children: vec![
                    MathmlNode {
                        name: name.into(),
                        text: text.into(),
                        ..MathmlNode::default()
                    },
                    MathmlNode {
                        name: "mi".into(),
                        text: "b".into(),
                        ..MathmlNode::default()
                    },
                ],
                ..MathmlNode::default()
            })
            .unwrap()
        };
        assert_eq!(tex("mo", ""), r"\operatorname{}b");
        assert_eq!(tex("mo", "\u{2003}\u{2003}"), r"\operatorname{\quad\quad}b");
        assert_eq!(tex("mo", "x1"), r"\operatorname{x1}b");
        assert_eq!(tex("mo", ":="), ":=b");
        assert_eq!(tex("mn", "\u{2005}"), r"\:b");
        assert_eq!(tex("ms", "\u{2003}"), "\\text{“\\quad ”}b");
        assert_eq!(
            tex("mtext", "^1\\.xy"),
            r"\text{\textasciicircum1\textbackslash.xy}b"
        );
    }

    #[test]
    fn typst_symbols_of_several_characters_are_escaped() {
        for (source, expected) in [
            (r"a\mathopen{\text{x(y}}c", r"a x\(y c"),
            (r"a\mathrel{\text{}}c", "a  c"),
            (r"\frac{1}{\mathrel{12}}", "frac(1, 12)"),
        ] {
            assert_eq!(typst::from_tex(source).unwrap(), expected, "{source}");
        }
    }
}
