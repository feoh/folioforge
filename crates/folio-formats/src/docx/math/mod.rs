//! Conversion between Office math and the TeX that the document model holds.
mod characters;
mod from_omml;
mod to_tex;

pub(crate) use from_omml::omml_to_tex;

/// How the text of a run is styled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TextStyle {
    Bold,
    Italic,
    Script,
    Fraktur,
    DoubleStruck,
    SansSerif,
    Monospace,
}

/// A mathematical expression, independent of the notation it came from.
#[derive(Clone, Debug, PartialEq)]
enum Expression {
    Number(String),
    /// A single letter or symbol.
    Character(char),
    /// A named function such as `sin`.
    Function(String),
    Text(String),
    Styled(TextStyle, Vec<Expression>),
    Group(Vec<Expression>),
    Fraction(Box<Expression>, Box<Expression>),
    Binomial(Box<Expression>, Box<Expression>),
    /// Base, subscript and superscript.
    Script(
        Option<Box<Expression>>,
        Option<Box<Expression>>,
        Option<Box<Expression>>,
    ),
    Under(Box<Expression>, Box<Expression>),
    Over(Box<Expression>, Box<Expression>),
    /// An accent mark over an expression.
    Accent(Option<char>, Box<Expression>),
    Overline(Box<Expression>),
    Underline(Box<Expression>),
    Root(Option<Box<Expression>>, Box<Expression>),
    /// Opening mark, parts with the mark before each but the first, closing mark.
    Delimited {
        open: Option<char>,
        separator: Option<char>,
        close: Option<char>,
        parts: Vec<Expression>,
    },
    Matrix(Vec<Vec<Expression>>),
    /// Lines aligned at their `&` marks.
    Aligned(Vec<Vec<Expression>>),
    Boxed(Box<Expression>),
    Phantom(Box<Expression>),
}

/// One expression for a sequence; a group only when it is not a single one.
fn group(mut expressions: Vec<Expression>) -> Expression {
    if expressions.len() == 1 {
        expressions.remove(0)
    } else {
        Expression::Group(expressions)
    }
}
