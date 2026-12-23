//! Values and content produced by evaluating a Typst document.
use super::functions::Builtin;
use super::show::Selector;
use regex_automata::meta::Regex;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Size of a value with every shared part counted each time it appears.
/// Dropping, comparing and converting values recurse into them, so the
/// evaluator refuses values over [`Extent::is_excessive`]'s limits.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Extent {
    depth: u32,
    weight: u32,
}

impl Extent {
    pub(crate) fn is_excessive(self) -> bool {
        self.depth > 512 || self.weight > 2_000_000
    }

    pub(crate) fn weight(self) -> usize {
        self.weight as usize
    }

    fn of_text(text: &str) -> Self {
        Self {
            depth: 0,
            weight: u32::try_from(text.len() / 16).unwrap_or(u32::MAX),
        }
    }
}

/// Extent of a container.
pub(crate) fn enclosing(parts: impl Iterator<Item = Extent>) -> Extent {
    let mut extent = parts.fold(Extent::default(), |total, part| Extent {
        depth: total.depth.max(part.depth),
        weight: total.weight.saturating_add(part.weight).saturating_add(1),
    });
    extent.depth += 1;
    extent
}

#[derive(Clone, Debug)]
pub(crate) struct Shared<T> {
    data: Rc<T>,
    extent: Extent,
}

impl<T> std::ops::Deref for Shared<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.data
    }
}

pub(crate) type Array = Shared<Vec<Value>>;
pub(crate) type Dict = Shared<Vec<(Rc<str>, Value)>>;
pub(crate) type Content = Shared<Vec<Node>>;

#[derive(Clone, Debug)]
pub(crate) enum Node {
    /// A text element.
    Text(Rc<str>),
    /// The characters inside a text element, which is what its body holds.
    Raw(Rc<str>),
    Label(Rc<str>),
    Element(Element),
}

#[derive(Clone, Debug)]
pub(crate) struct Element {
    pub(crate) name: &'static str,
    fields: Shared<BTreeMap<Rc<str>, Value>>,
}

impl Element {
    pub(crate) fn new(name: &'static str, fields: BTreeMap<Rc<str>, Value>) -> Self {
        let extent = enclosing(fields.values().map(Value::extent));
        Self {
            name,
            fields: Shared {
                data: Rc::new(fields),
                extent,
            },
        }
    }

    pub(crate) fn fields(&self) -> &BTreeMap<Rc<str>, Value> {
        &self.fields
    }

    pub(crate) fn field(&self, name: &str) -> Option<&Value> {
        self.fields.get(name)
    }

    /// A field as content, if it can be displayed.
    pub(crate) fn content(&self, name: &str) -> Option<Content> {
        self.field(name).map(Value::display)
    }

    pub(crate) fn array(&self, name: &str) -> &[Value] {
        match self.field(name) {
            Some(Value::Array(items)) => items,
            _ => &[],
        }
    }
}

pub(crate) fn array(items: Vec<Value>) -> Array {
    Shared {
        extent: enclosing(items.iter().map(Value::extent)),
        data: Rc::new(items),
    }
}

pub(crate) fn dict(entries: Vec<(Rc<str>, Value)>) -> Dict {
    Shared {
        extent: enclosing(entries.iter().map(|(_, value)| value.extent())),
        data: Rc::new(entries),
    }
}

pub(crate) fn content(nodes: Vec<Node>) -> Content {
    let extent = enclosing(nodes.iter().map(|node| match node {
        Node::Element(element) => element.fields.extent,
        Node::Text(text) | Node::Raw(text) | Node::Label(text) => Extent::of_text(text),
    }));
    Shared {
        extent,
        data: Rc::new(nodes),
    }
}

pub(crate) fn text_content(text: &str) -> Content {
    content(if text.is_empty() {
        Vec::new()
    } else {
        vec![Node::Text(text.into())]
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Unit {
    Pt,
    Em,
    Mm,
    Cm,
    In,
    Percent,
}

impl Unit {
    fn name(self) -> &'static str {
        match self {
            Self::Pt => "pt",
            Self::Em => "em",
            Self::Mm => "mm",
            Self::Cm => "cm",
            Self::In => "in",
            Self::Percent => "%",
        }
    }

    pub(crate) fn points(self) -> Option<f64> {
        match self {
            Self::Pt => Some(1.0),
            Self::Mm => Some(2.835),
            Self::Cm => Some(28.35),
            Self::In => Some(72.0),
            Self::Em | Self::Percent => None,
        }
    }
}

/// A sum of at most one absolute, one font-relative and one ratio term.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Length(pub(crate) Vec<(f64, Unit)>);

impl Length {
    pub(crate) fn add(&self, other: &Self) -> Self {
        let mut terms = self.0.clone();
        for (amount, unit) in &other.0 {
            if *amount == 0.0 {
                continue;
            }
            let same_kind = |term: &(f64, Unit)| {
                term.1 == *unit || (term.1.points().is_some() && unit.points().is_some())
            };
            if let Some(term) = terms.iter_mut().find(|term| same_kind(term)) {
                if term.1 == *unit {
                    term.0 += amount;
                } else if let (Some(left), Some(right)) = (term.1.points(), unit.points()) {
                    *term = (term.0 * left + amount * right, Unit::Pt);
                }
            } else {
                terms.push((*amount, *unit));
            }
        }
        terms.sort_by_key(|(_, unit)| *unit == Unit::Percent);
        Self(terms)
    }

    pub(crate) fn scale(&self, factor: f64) -> Self {
        Self(
            self.0
                .iter()
                .map(|(amount, unit)| (amount * factor, *unit))
                .collect(),
        )
    }

    pub(crate) fn single(&self) -> Option<(f64, Unit)> {
        match self.0.as_slice() {
            [term] => Some(*term),
            _ => None,
        }
    }

    pub(crate) fn repr(&self) -> String {
        let mut output = String::new();
        for (index, (amount, unit)) in self.0.iter().enumerate() {
            if index > 1 {
                output = format!("({output})");
            }
            if index > 0 {
                output.push_str(" + ");
            }
            if *unit == Unit::Percent {
                output.push_str(&percent(*amount));
            } else {
                output.push_str(&float(*amount));
                output.push_str(unit.name());
            }
        }
        output
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Horizontal {
    Start,
    End,
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Vertical {
    Top,
    Horizon,
    Bottom,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Color {
    /// Red, green, blue and opacity, from 0 to 1.
    Rgb([f64; 4]),
    Cmyk([f64; 4]),
    Luma(f64),
}

#[derive(Clone, Debug)]
pub(crate) struct Symbol {
    pub(crate) text: Rc<str>,
    /// May be called in math to place the symbol over an argument.
    pub(crate) accent: bool,
    /// Remaining modifiers and the character each combination selects.
    pub(crate) variants: Rc<Vec<(String, String)>>,
}

impl Symbol {
    pub(crate) fn new(accent: bool, variants: Vec<(String, String)>) -> Option<Self> {
        let modifiers = |name: &str| name.split('.').filter(|part| !part.is_empty()).count();
        let (_, text) = variants
            .iter()
            .min_by_key(|(name, _)| modifiers(name))?
            .clone();
        Some(Self {
            text: text.as_str().into(),
            accent,
            variants: Rc::new(variants),
        })
    }

    pub(crate) fn modified(&self, modifier: &str) -> Option<Self> {
        let variants = self
            .variants
            .iter()
            .filter_map(|(name, text)| {
                let mut parts: Vec<_> = name.split('.').collect();
                let index = parts.iter().position(|part| *part == modifier)?;
                parts.remove(index);
                Some((parts.join("."), text.clone()))
            })
            .collect();
        Self::new(self.accent, variants)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Pattern {
    pub(crate) source: Rc<str>,
    pub(crate) regex: Regex,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct DateTime {
    pub(crate) date: Option<(i64, u8, u8)>,
    pub(crate) time: Option<(u8, u8, u8)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Module {
    Calc,
    Emoji,
    Html,
    Math,
    Std,
    Sym,
    Sys,
}

impl Module {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Calc => "calc",
            Self::Emoji => "emoji",
            Self::Html => "html",
            Self::Math => "math",
            Self::Std => "std",
            Self::Sym => "sym",
            Self::Sys => "sys",
        }
    }
}

/// Source of a user-defined function, with the variables it refers to.
#[derive(Debug)]
pub(crate) struct Closure {
    pub(crate) name: Option<Rc<str>>,
    /// A `Closure` or `Contextual` syntax node.
    pub(crate) node: typst_syntax::SyntaxNode,
    pub(crate) defaults: Vec<(Rc<str>, Value)>,
    pub(crate) captured: BTreeMap<Rc<str>, Value>,
    pub(crate) extent: Extent,
}

#[derive(Clone, Debug)]
pub(crate) enum Function {
    Element(&'static str),
    Builtin(Builtin),
    Closure(Rc<Closure>),
    /// A method, with the value it was looked up on.
    Method(Rc<(Value, &'static str)>, Extent),
    With(Rc<(Function, Arguments)>, Extent),
    Where(Rc<Selector>),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Arguments {
    pub(crate) positional: Vec<Value>,
    pub(crate) named: Vec<(Rc<str>, Value)>,
}

impl Arguments {
    pub(crate) fn extent(&self) -> Extent {
        let named = self.named.iter().map(|(_, value)| value);
        enclosing(self.positional.iter().chain(named).map(Value::extent))
    }

    pub(crate) fn named(&self, name: &str) -> Option<&Value> {
        self.named
            .iter()
            .rev()
            .find(|(key, _)| key.as_ref() == name)
            .map(|(_, value)| value)
    }

    pub(crate) fn set(&mut self, name: Rc<str>, value: Value) {
        self.named.retain(|(key, _)| *key != name);
        self.named.push((name, value));
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Value {
    None,
    Auto,
    Bool(bool),
    Int(i128),
    Float(f64),
    Ratio(f64),
    Length(Length),
    /// Degrees.
    Angle(f64),
    Fraction(f64),
    Color(Color),
    Symbol(Symbol),
    Str(Rc<str>),
    Regex(Rc<Pattern>),
    DateTime(DateTime),
    Version(Rc<Vec<i128>>),
    Bytes(Rc<Vec<u8>>),
    Label(Rc<str>),
    Content(Content),
    Array(Array),
    Dict(Dict),
    Function(Function),
    Arguments(Rc<Arguments>, Extent),
    Module(Module),
    Type(&'static str),
    Direction(&'static str),
    Alignment(Option<Horizontal>, Option<Vertical>),
    Stroke(Rc<BTreeMap<Rc<str>, Value>>),
    Counter(Rc<str>),
}

impl Value {
    pub(crate) fn str(text: &str) -> Self {
        Self::Str(text.into())
    }

    pub(crate) fn array(items: Vec<Value>) -> Self {
        Self::Array(array(items))
    }

    pub(crate) fn dict(entries: Vec<(Rc<str>, Value)>) -> Self {
        Self::Dict(dict(entries))
    }

    pub(crate) fn content(nodes: Vec<Node>) -> Self {
        Self::Content(content(nodes))
    }

    pub(crate) fn element(name: &'static str, fields: BTreeMap<Rc<str>, Value>) -> Self {
        Self::content(vec![Node::Element(Element::new(name, fields))])
    }

    pub(crate) fn extent(&self) -> Extent {
        match self {
            Self::Str(text) => Extent::of_text(text),
            Self::Content(content) => content.extent,
            Self::Array(items) => items.extent,
            Self::Dict(entries) => entries.extent,
            Self::Arguments(_, extent)
            | Self::Function(Function::Method(_, extent) | Function::With(_, extent)) => *extent,
            Self::Function(Function::Closure(closure)) => closure.extent,
            Self::Function(Function::Where(selector)) => selector.extent(),
            _ => Extent::default(),
        }
    }

    /// How much work it takes to copy the value once.
    pub(crate) fn size(&self) -> usize {
        match self {
            Self::Str(text) => text.len() / 16 + 1,
            Self::Array(items) => items.len(),
            Self::Dict(entries) => entries.len(),
            Self::Content(content) => content.len(),
            _ => 1,
        }
    }

    pub(crate) fn type_name(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Auto => "auto",
            Self::Bool(_) => "boolean",
            Self::Int(_) => "integer",
            Self::Float(_) => "float",
            Self::Ratio(_) => "ratio",
            Self::Length(_) => "length",
            Self::Angle(_) => "angle",
            Self::Fraction(_) => "fraction",
            Self::Color(_) => "color",
            Self::Symbol(_) => "symbol",
            Self::Str(_) => "string",
            Self::Regex(_) => "regex",
            Self::DateTime(_) => "datetime",
            Self::Version(_) => "version",
            Self::Bytes(_) => "bytes",
            Self::Label(_) => "label",
            Self::Content(_) => "content",
            Self::Array(_) => "array",
            Self::Dict(_) => "dictionary",
            Self::Function(_) => "function",
            Self::Arguments(..) => "arguments",
            Self::Module(_) => "module",
            Self::Type(_) => "type",
            Self::Direction(_) => "direction",
            Self::Alignment(..) => "alignment",
            Self::Stroke(_) => "stroke",
            Self::Counter(_) => "counter",
        }
    }

    pub(crate) fn is_content_like(&self) -> bool {
        matches!(self, Self::Content(_) | Self::Str(_) | Self::Symbol(_))
    }

    /// The content a value shows when it is placed in markup.
    pub(crate) fn display(&self) -> Content {
        match self {
            Self::Content(content) => content.clone(),
            Self::None | Self::Function(_) => content(Vec::new()),
            Self::Str(text) => text_content(text),
            Self::Label(label) => content(vec![Node::Label(label.clone())]),
            other => text_content(&other.repr()),
        }
    }

    /// Text of a string-like value.
    pub(crate) fn text(&self) -> Option<String> {
        match self {
            Self::Str(text) => Some(text.to_string()),
            Self::Symbol(symbol) => Some(symbol.text.to_string()),
            Self::Content(content) => {
                let mut output = String::new();
                plain_text(content, &mut output);
                Some(output)
            }
            _ => None,
        }
    }

    pub(crate) fn repr(&self) -> String {
        let mut output = String::new();
        write_repr(self, &mut output);
        output
    }

    pub(crate) fn equals(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::None, Self::None) | (Self::Auto, Self::Auto) => true,
            (Self::Bool(left), Self::Bool(right)) => left == right,
            (Self::Int(left), Self::Int(right)) => left == right,
            (Self::Float(left), Self::Float(right))
            | (Self::Ratio(left), Self::Ratio(right))
            | (Self::Angle(left), Self::Angle(right))
            | (Self::Fraction(left), Self::Fraction(right)) => left == right,
            (Self::Int(int), Self::Float(float)) | (Self::Float(float), Self::Int(int)) => {
                *int as f64 == *float
            }
            (Self::Length(left), Self::Length(right)) => {
                left == right
                    || match (left.single(), right.single()) {
                        (Some((left, unit)), Some((right, other))) => unit
                            .points()
                            .zip(other.points())
                            .is_some_and(|(unit, other)| left * unit == right * other),
                        _ => false,
                    }
            }
            (Self::Color(left), Self::Color(right)) => left == right,
            (Self::Symbol(left), Self::Symbol(right)) => left.text == right.text,
            // The reference converter never finds labels equal.
            (Self::Str(left), Self::Str(right)) => left == right,
            (Self::Regex(left), Self::Regex(right)) => left.source == right.source,
            (Self::DateTime(left), Self::DateTime(right)) => left == right,
            (Self::Version(left), Self::Version(right)) => left == right,
            (Self::Bytes(left), Self::Bytes(right)) => left == right,
            (Self::Type(left), Self::Type(right)) => left == right,
            (Self::Type(name), Self::Str(text)) | (Self::Str(text), Self::Type(name)) => {
                **text == **name
            }
            (Self::Direction(left), Self::Direction(right)) => left == right,
            (Self::Module(left), Self::Module(right)) => left == right,
            (Self::Alignment(..), Self::Alignment(..)) => self.repr() == other.repr(),
            (Self::Array(left), Self::Array(right)) => {
                left.len() == right.len()
                    && left
                        .iter()
                        .zip(right.iter())
                        .all(|(left, right)| left.equals(right))
            }
            (Self::Dict(left), Self::Dict(right)) => {
                left.len() == right.len()
                    && left.iter().all(|(key, value)| {
                        right
                            .iter()
                            .any(|(other, candidate)| key == other && value.equals(candidate))
                    })
            }
            (Self::Content(left), Self::Content(right)) => {
                left.len() == right.len()
                    && left
                        .iter()
                        .zip(right.iter())
                        .all(|(left, right)| match (left, right) {
                            (Node::Text(left), Node::Text(right))
                            | (Node::Raw(left), Node::Raw(right))
                            | (Node::Label(left), Node::Label(right)) => left == right,
                            (Node::Element(left), Node::Element(right)) => {
                                left.name == right.name
                                    && left.fields().len() == right.fields().len()
                                    && left.fields().iter().all(|(name, value)| {
                                        right.field(name).is_some_and(|other| value.equals(other))
                                    })
                            }
                            _ => false,
                        })
            }
            _ => false,
        }
    }
}

/// Text of content, ignoring everything that is not text.
pub(crate) fn plain_text(content: &Content, output: &mut String) {
    for node in content.iter() {
        match node {
            Node::Text(text) | Node::Raw(text) => output.push_str(text),
            Node::Label(_) => {}
            Node::Element(element) => {
                for name in ["body", "text"] {
                    match element.field(name) {
                        Some(Value::Content(body)) => plain_text(body, output),
                        Some(Value::Str(text)) => output.push_str(text),
                        _ => {}
                    }
                }
            }
        }
    }
}

/// Digits of a floating-point number as Haskell shows them.
pub(crate) fn float(number: f64) -> String {
    if number.is_nan() {
        return "NaN".to_owned();
    }
    if number.is_infinite() {
        return if number > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        }
        .to_owned();
    }
    let magnitude = number.abs();
    if magnitude == 0.0 || (0.1..1e7).contains(&magnitude) {
        let digits = number.to_string();
        return if digits.contains('.') {
            digits
        } else {
            format!("{digits}.0")
        };
    }
    let scientific = format!("{number:e}");
    match scientific.split_once('e') {
        Some((mantissa, exponent)) if !mantissa.contains('.') => format!("{mantissa}.0e{exponent}"),
        _ => scientific,
    }
}

fn percent(ratio: f64) -> String {
    // The product is off by a few units in the last place for most ratios.
    format!("{}%", (ratio * 100.0 + 1e-9).floor())
}

fn write_string(text: &str, output: &mut String) {
    output.push('"');
    for character in text.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            other => output.push(other),
        }
    }
    output.push('"');
}

/// Longest list that stays on one line.
const LINE_LIMIT: usize = 30;

/// Write a delimited list, breaking after every comma when it is long or
/// spans lines.
fn write_list(items: Vec<String>, open: &str, close: &str, output: &mut String) {
    let width: usize = items.iter().map(|item| item.chars().count() + 2).sum();
    let broken = width > LINE_LIMIT || items.iter().any(|item| item.contains('\n'));
    output.push_str(open);
    output.push_str(&items.join(if broken { ",\n" } else { ", " }));
    output.push_str(close);
}

fn write_repr(value: &Value, output: &mut String) {
    match value {
        Value::None => output.push_str("none"),
        Value::Auto => output.push_str("auto"),
        Value::Bool(value) => output.push_str(if *value { "true" } else { "false" }),
        Value::Int(value) => output.push_str(&value.to_string()),
        Value::Float(value) => output.push_str(&float(*value)),
        Value::Ratio(value) => output.push_str(&percent(*value)),
        Value::Length(length) => output.push_str(&length.repr()),
        Value::Angle(degrees) => output.push_str(&format!("{}deg", float(*degrees))),
        Value::Fraction(value) => output.push_str(&format!("{}fr", float(*value))),
        Value::Color(color) => {
            let (name, parts) = match color {
                Color::Rgb(parts) => ("rgb", parts.as_slice()),
                Color::Cmyk(parts) => ("cmyk", parts.as_slice()),
                Color::Luma(part) => ("luma", std::slice::from_ref(part)),
            };
            let parts: Vec<_> = parts.iter().map(|part| percent(*part)).collect();
            output.push_str(&format!("{name}({})", parts.join(",")));
        }
        Value::Symbol(symbol) => output.push_str(&symbol.text),
        Value::Str(text) => write_string(text, output),
        Value::Regex(pattern) => output.push_str(&format!("/{}/", pattern.source)),
        Value::DateTime(value) => output.push_str(&display_datetime(value)),
        Value::Version(parts) => {
            let parts: Vec<_> = parts.iter().map(ToString::to_string).collect();
            output.push_str(&parts.join("."));
        }
        Value::Bytes(bytes) => output.push_str(&format!("bytes({})", bytes.len())),
        Value::Label(label) => output.push_str(&format!("<{label}>")),
        Value::Content(content) => write_content(content, output),
        Value::Array(items) => {
            write_list(items.iter().map(Value::repr).collect(), "(", ")", output);
        }
        Value::Dict(entries) => write_list(
            entries
                .iter()
                .map(|(key, value)| format!("{key}: {}", value.repr()))
                .collect(),
            "(",
            ")",
            output,
        ),
        Value::Arguments(arguments, _) => write_list(
            arguments
                .named
                .iter()
                .map(|(key, value)| format!("{key}: {}", value.repr()))
                .chain(arguments.positional.iter().map(Value::repr))
                .collect(),
            "(",
            ")",
            output,
        ),
        Value::Function(_) => {}
        Value::Module(module) => output.push_str(&format!("<module {}>", module.name())),
        Value::Type(name) => output.push_str(match *name {
            "integer" => "int",
            name => name,
        }),
        Value::Direction(name) => output.push_str(name),
        Value::Alignment(horizontal, vertical) => {
            let horizontal = horizontal.map(|value| match value {
                Horizontal::Start => "start",
                Horizontal::End => "end",
                Horizontal::Left => "left",
                Horizontal::Center => "center",
                Horizontal::Right => "right",
            });
            let vertical = vertical.map(|value| match value {
                Vertical::Top => "top",
                Vertical::Horizon => "horizon",
                Vertical::Bottom => "bottom",
            });
            match (horizontal, vertical) {
                (Some(horizontal), Some(vertical)) => {
                    output.push_str(&format!("Axes({horizontal}, {vertical})"));
                }
                (None, None) => output.push_str("none"),
                (only, other) => output.push_str(only.or(other).unwrap_or_default()),
            }
        }
        Value::Stroke(fields) => {
            let parts: Vec<_> = ["thickness", "paint"]
                .iter()
                .filter_map(|name| fields.get(*name))
                .filter(|value| !matches!(value, Value::Auto))
                .map(Value::repr)
                .collect();
            output.push_str(&parts.join(" + "));
        }
        Value::Counter(name) => output.push_str(&format!("counter({name})")),
    }
}

fn write_content(content: &Content, output: &mut String) {
    let nodes: Vec<_> = content
        .iter()
        .map(|node| match node {
            Node::Text(text) => format!("text(body: [{text}])"),
            Node::Raw(text) => format!("[{text}]"),
            Node::Label(label) => format!("<{label}>"),
            Node::Element(element) => {
                let fields: Vec<_> = element
                    .fields()
                    .iter()
                    .map(|(name, value)| format!("{name}: {}", value.repr()))
                    .collect();
                format!("{}({})", element.name, fields.join(",\n"))
            }
        })
        .collect();
    match nodes.as_slice() {
        [] => output.push_str("{ }"),
        [node] => output.push_str(node),
        nodes => output.push_str(&format!("{{ {} }}", nodes.join(",\n"))),
    }
}

pub(crate) fn display_datetime(value: &DateTime) -> String {
    let date = value
        .date
        .map(|(year, month, day)| format!("{year:04}-{month:02}-{day:02}"));
    let time = value
        .time
        .map(|(hour, minute, second)| format!("{hour:02}:{minute:02}:{second:02}"));
    match (date, time) {
        (Some(date), Some(time)) => format!("{time} {date}"),
        (date, time) => date.or(time).unwrap_or_default(),
    }
}
