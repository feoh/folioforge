//! The part of Typst's standard library that a document converter needs:
//! operators, modules, constructors and built-in functions.
use super::elements;
use super::eval::{Evaluator, Failure, Outcome, deny_path, fail, items, merge};
use super::names::{EMOJI, SYMBOLS};
use super::show::Selector;
use super::value::{
    Arguments, Color, Content, DateTime, Element, Function, Horizontal, Length, Module, Node,
    Pattern, Symbol, Unit, Value, Vertical, array, content, enclosing,
};
use std::collections::BTreeMap;
use std::rc::Rc;
use typst_syntax::ast::{BinOp, UnOp};

pub(super) use super::methods::{MUTATING, clusters, method, method_name, mutate, position};

pub(crate) type Run = fn(&mut Evaluator, Arguments) -> Outcome<Value>;

#[derive(Clone, Copy)]
pub(crate) struct Builtin {
    pub(super) name: &'static str,
    pub(super) run: Run,
}

impl std::fmt::Debug for Builtin {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.name)
    }
}

/// Longest regular expression, and the memory its automaton may use.
const PATTERN_BYTES: usize = 4096;
const PATTERN_MEMORY: usize = 1024 * 1024;

const LOREM: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat. Duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur. Excepteur sint occaecat cupidatat non proident, sunt in culpa qui officia deserunt mollit anim id est laborum.";

/// Symbols that take an argument in math and go over it.
const ACCENTS: &[&str] = &[
    "acute", "arrow", "breve", "caron", "circle", "compose", "dash", "diaer", "dot", "grave",
    "harpoon", "hat", "macron", "minus", "tilde",
];

const COLORS: &[(&str, [f64; 3])] = &[
    ("aqua", [127.0, 219.0, 255.0]),
    ("black", [0.0, 0.0, 0.0]),
    ("blue", [0.0, 116.0, 217.0]),
    ("eastern", [35.0, 157.0, 173.0]),
    ("fuchsia", [240.0, 18.0, 190.0]),
    ("gray", [170.0, 170.0, 170.0]),
    ("green", [46.0, 204.0, 64.0]),
    ("lime", [1.0, 255.0, 112.0]),
    ("maroon", [133.0, 20.0, 75.0]),
    ("navy", [0.0, 31.0, 63.0]),
    ("olive", [61.0, 153.0, 112.0]),
    ("orange", [255.0, 133.0, 27.0]),
    ("purple", [177.0, 13.0, 201.0]),
    ("red", [255.0, 65.0, 54.0]),
    ("silver", [221.0, 221.0, 221.0]),
    ("teal", [57.0, 204.0, 204.0]),
    ("white", [255.0, 255.0, 255.0]),
    ("yellow", [255.0, 220.0, 0.0]),
];

const TYPES: &[(&str, &str)] = &[
    ("alignment", "alignment"),
    ("array", "array"),
    ("bytes", "bytes"),
    ("color", "color"),
    ("content", "content"),
    ("dictionary", "dictionary"),
    ("float", "float"),
    ("int", "integer"),
    ("label", "label"),
    ("length", "length"),
    ("path", "path"),
    ("regex", "regex"),
    ("str", "string"),
    ("stroke", "stroke"),
    ("symbol", "symbol"),
    ("version", "version"),
];

const BUILTINS: &[Builtin] = &[
    builtin("assert", assert),
    builtin("cmyk", cmyk),
    builtin("counter", counter),
    builtin("csv", denied_file),
    builtin("datetime", datetime),
    builtin("eval", eval),
    builtin("json", json),
    builtin("lorem", lorem),
    builtin("lower", lower),
    builtin("luma", luma),
    builtin("measure", measure),
    builtin("numbering", numbering),
    builtin("panic", panic),
    builtin("range", range),
    builtin("read", denied_file),
    builtin("repr", repr),
    builtin("rgb", rgb),
    builtin("style", style),
    builtin("toml", denied_file),
    builtin("type", type_of),
    builtin("upper", upper),
    builtin("xml", denied_file),
    builtin("yaml", yaml),
];

const OPERATORS: &[(&str, bool)] = &[
    ("Pr", true),
    ("arccos", false),
    ("arcsin", false),
    ("arctan", false),
    ("arg", false),
    ("cos", false),
    ("cosh", false),
    ("cot", false),
    ("coth", false),
    ("csc", false),
    ("csch", false),
    ("ctg", false),
    ("deg", false),
    ("det", true),
    ("dim", false),
    ("exp", false),
    ("gcd", true),
    ("hom", false),
    ("id", true),
    ("im", true),
    ("inf", true),
    ("ker", false),
    ("lcm", false),
    ("lg", false),
    ("lim", true),
    ("liminf", true),
    ("limsup", true),
    ("ln", false),
    ("log", false),
    ("max", true),
    ("min", true),
    ("mod", false),
    ("sec", false),
    ("sech", false),
    ("sin", false),
    ("sinh", false),
    ("sup", true),
    ("tan", false),
    ("tanh", false),
    ("tg", false),
    ("tr", true),
];

const SPACES: &[(&str, &str)] = &[
    ("med", "\u{2005}"),
    ("quad", "\u{2003}"),
    ("thick", "\u{2004}"),
    ("thin", "\u{2009}"),
    ("wide", "\u{2003}\u{2003}"),
];

const CALC: &[Builtin] = &[
    builtin("abs", |_, arguments| {
        Ok(match first(&arguments)? {
            Value::Int(value) => Value::Int(value.checked_abs().ok_or_else(overflow)?),
            value => Value::Float(number(value)?.abs()),
        })
    }),
    builtin("acos", |_, arguments| inverse(&arguments, f64::acos)),
    builtin("asin", |_, arguments| inverse(&arguments, f64::asin)),
    builtin("atan", |_, arguments| inverse(&arguments, f64::atan)),
    builtin("atan2", |_, arguments| {
        Ok(Value::Angle(
            number(nth(&arguments, 1)?)?.atan2(number(first(&arguments)?)?),
        ))
    }),
    builtin("binom", |_, arguments| {
        let (total, chosen) = (integer(nth(&arguments, 0)?)?, integer(nth(&arguments, 1)?)?);
        if chosen < 0 || chosen > total {
            return Ok(Value::Int(0));
        }
        let mut result: i128 = 1;
        for step in 1..=chosen.min(total - chosen).min(1024) {
            result = result.checked_mul(total - step + 1).ok_or_else(overflow)? / step;
        }
        Ok(Value::Int(result))
    }),
    builtin("ceil", |_, arguments| rounded(&arguments, f64::ceil)),
    builtin("clamp", |evaluator, arguments| {
        let (value, low, high) = (
            nth(&arguments, 0)?.clone(),
            nth(&arguments, 1)?.clone(),
            nth(&arguments, 2)?.clone(),
        );
        let raised = extreme(evaluator, vec![value, low], std::cmp::Ordering::Greater)?;
        extreme(evaluator, vec![raised, high], std::cmp::Ordering::Less)
    }),
    builtin("cos", |_, arguments| float_function(&arguments, f64::cos)),
    builtin("cosh", |_, arguments| float_function(&arguments, f64::cosh)),
    builtin("even", |_, arguments| {
        Ok(Value::Bool(integer(first(&arguments)?)? % 2 == 0))
    }),
    builtin("exp", |_, arguments| float_function(&arguments, f64::exp)),
    builtin("fact", |_, arguments| {
        product(1, integer(first(&arguments)?)?)
    }),
    builtin("floor", |_, arguments| rounded(&arguments, f64::floor)),
    builtin("fract", |_, arguments| {
        Ok(match first(&arguments)? {
            Value::Int(_) => Value::Int(0),
            value => Value::Float(number(value)?.fract()),
        })
    }),
    builtin("gcd", |_, arguments| {
        Ok(Value::Int(gcd(
            integer(nth(&arguments, 0)?)?,
            integer(nth(&arguments, 1)?)?,
        )))
    }),
    builtin("lcm", |_, arguments| {
        let (left, right) = (integer(nth(&arguments, 0)?)?, integer(nth(&arguments, 1)?)?);
        let divisor = gcd(left, right);
        if divisor == 0 {
            return Ok(Value::Int(0));
        }
        let multiple = (left / divisor).checked_mul(right).ok_or_else(overflow)?;
        Ok(Value::Int(multiple.checked_abs().ok_or_else(overflow)?))
    }),
    builtin("ln", |_, arguments| float_function(&arguments, f64::ln)),
    builtin("log", |_, arguments| {
        let base = match arguments.named("base").or(arguments.positional.get(1)) {
            Some(base) => number(base)?,
            None => 10.0,
        };
        let value = number(first(&arguments)?)?;
        Ok(Value::Float(if base == 10.0 {
            value.log10()
        } else if base == 2.0 {
            value.log2()
        } else {
            value.ln() / base.ln()
        }))
    }),
    builtin("max", |evaluator, arguments| {
        extreme(evaluator, arguments.positional, std::cmp::Ordering::Greater)
    }),
    builtin("min", |evaluator, arguments| {
        extreme(evaluator, arguments.positional, std::cmp::Ordering::Less)
    }),
    builtin("norm", |_, arguments| {
        let mut sum = 0.0;
        for value in &arguments.positional {
            sum += number(value)?.powi(2);
        }
        Ok(Value::Float(sum.sqrt()))
    }),
    builtin("odd", |_, arguments| {
        Ok(Value::Bool(integer(first(&arguments)?)? % 2 != 0))
    }),
    builtin("perm", |_, arguments| {
        let (total, chosen) = (integer(nth(&arguments, 0)?)?, integer(nth(&arguments, 1)?)?);
        if chosen > total {
            return Ok(Value::Int(0));
        }
        product(total.saturating_sub(chosen).saturating_add(1), total)
    }),
    builtin("pow", |_, arguments| {
        let (base, exponent) = (nth(&arguments, 0)?, nth(&arguments, 1)?);
        let whole = matches!(exponent, Value::Int(_));
        let exponent = number(exponent)?.floor();
        if exponent.abs() > 1e6 {
            return fail("exponent is too large");
        }
        if let (Value::Int(base), true) = (base, whole && exponent >= 0.0) {
            return base
                .checked_pow(exponent as u32)
                .map_or_else(|| Err(overflow()), |power| Ok(Value::Int(power)));
        }
        Ok(Value::Float(number(base)?.powi(exponent as i32)))
    }),
    builtin("quo", |_, arguments| {
        let (left, right) = (nth(&arguments, 0)?, nth(&arguments, 1)?);
        if let (Value::Int(left), Value::Int(right)) = (left, right) {
            return left
                .checked_div(*right)
                .map_or_else(|| fail("division by zero"), |value| Ok(Value::Int(value)));
        }
        whole((number(left)? / number(right)?).trunc())
    }),
    builtin("rem", |_, arguments| {
        let (left, right) = (nth(&arguments, 0)?, nth(&arguments, 1)?);
        if let (Value::Int(left), Value::Int(right)) = (left, right) {
            return left
                .checked_rem(*right)
                .map_or_else(|| fail("division by zero"), |value| Ok(Value::Int(value)));
        }
        Ok(Value::Float(number(left)? % number(right)?))
    }),
    builtin("round", |_, arguments| {
        let value = first(&arguments)?;
        let digits = match arguments.named("digits") {
            Some(digits) => integer(digits)?.clamp(-300, 300) as i32,
            None => 0,
        };
        if matches!(value, Value::Int(_)) {
            return Ok(value.clone());
        }
        if digits <= 0 {
            return whole(number(value)?.round_ties_even());
        }
        let factor = 10f64.powi(digits);
        Ok(Value::Float(
            (number(value)? * factor).round_ties_even() / factor,
        ))
    }),
    builtin("sin", |_, arguments| float_function(&arguments, f64::sin)),
    builtin("sinh", |_, arguments| float_function(&arguments, f64::sinh)),
    builtin("sqrt", |_, arguments| float_function(&arguments, f64::sqrt)),
    builtin("tan", |_, arguments| float_function(&arguments, f64::tan)),
    builtin("tanh", |_, arguments| float_function(&arguments, f64::tanh)),
    builtin("trunc", |_, arguments| rounded(&arguments, f64::trunc)),
];

const fn builtin(name: &'static str, run: Run) -> Builtin {
    Builtin { name, run }
}

fn overflow() -> Failure {
    Failure::from("integer overflow".to_owned())
}

pub(super) fn nth(arguments: &Arguments, index: usize) -> Outcome<&Value> {
    arguments
        .positional
        .get(index)
        .map_or_else(|| fail("Not enough arguments"), Ok)
}

pub(super) fn first(arguments: &Arguments) -> Outcome<&Value> {
    nth(arguments, 0)
}

pub(super) fn integer(value: &Value) -> Outcome<i128> {
    match value {
        Value::Int(value) => Ok(*value),
        Value::Float(value) if value.is_finite() && value.abs() < 1e30 => Ok(value.trunc() as i128),
        Value::Bool(value) => Ok((*value).into()),
        Value::Str(text) => {
            let (digits, negative) = match text.trim().strip_prefix('-') {
                Some(rest) => (rest, true),
                None => (text.trim(), false),
            };
            let parsed = match digits.get(..2) {
                Some("0x") => i128::from_str_radix(&digits[2..], 16),
                Some("0o") => i128::from_str_radix(&digits[2..], 8),
                Some("0b") => i128::from_str_radix(&digits[2..], 2),
                _ => digits.parse(),
            };
            match parsed {
                Ok(number) if !digits.starts_with(['+', '-']) => {
                    Ok(if negative { -number } else { number })
                }
                _ => fail(format!("Cannot convert {text:?} to integer")),
            }
        }
        other => fail(format!("Cannot convert {} to integer", other.type_name())),
    }
}

pub(super) fn number(value: &Value) -> Outcome<f64> {
    match value {
        Value::Int(value) => Ok(*value as f64),
        Value::Float(value) | Value::Ratio(value) => Ok(*value),
        Value::Str(text) => match text.trim().parse() {
            Ok(number) => Ok(number),
            Err(_) => fail(format!("Cannot convert {text:?} to double")),
        },
        other => fail(format!("Cannot convert {} to double", other.type_name())),
    }
}

fn float_function(arguments: &Arguments, function: fn(f64) -> f64) -> Outcome<Value> {
    Ok(Value::Float(function(number(first(arguments)?)?)))
}

fn inverse(arguments: &Arguments, function: fn(f64) -> f64) -> Outcome<Value> {
    Ok(Value::Angle(function(number(first(arguments)?)?)))
}

fn whole(value: f64) -> Outcome<Value> {
    if value.is_finite() && value.abs() < 1e38 {
        Ok(Value::Int(value as i128))
    } else {
        fail("number is out of range")
    }
}

fn rounded(arguments: &Arguments, function: fn(f64) -> f64) -> Outcome<Value> {
    match first(arguments)? {
        Value::Int(value) => Ok(Value::Int(*value)),
        value => whole(function(number(value)?)),
    }
}

fn product(from: i128, to: i128) -> Outcome<Value> {
    let mut result: i128 = 1;
    for factor in from.max(1)..=to {
        result = result.checked_mul(factor).ok_or_else(overflow)?;
    }
    Ok(Value::Int(result))
}

fn gcd(left: i128, right: i128) -> i128 {
    let (mut left, mut right) = (left.saturating_abs(), right.saturating_abs());
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

fn extreme(
    evaluator: &mut Evaluator,
    values: Vec<Value>,
    wanted: std::cmp::Ordering,
) -> Outcome<Value> {
    let mut values = values.into_iter();
    let Some(mut best) = values.next() else {
        return fail("one or more arguments are required");
    };
    for value in values {
        if compare(evaluator, &value, &best)? == wanted {
            best = value;
        }
    }
    Ok(best)
}

// Modules

pub(super) fn member(module: Module, name: &str) -> Option<Value> {
    match module {
        Module::Std => standard(name),
        Module::Calc => match name {
            "e" => Some(Value::Float(std::f64::consts::E)),
            "pi" => Some(Value::Float(std::f64::consts::PI)),
            "tau" => Some(Value::Float(std::f64::consts::TAU)),
            _ => find(CALC, name),
        },
        Module::Math => math_member(name),
        Module::Sym => symbol_family(SYMBOLS, name, true).map(Value::Symbol),
        Module::Emoji => symbol_family(EMOJI, name, false).map(Value::Symbol),
        Module::Sys => match name {
            "version" => Some(Value::Version(Rc::new(vec![0, 14, 0]))),
            "inputs" => Some(Value::dict(vec![(
                "typst-hs-version".into(),
                Value::str("0.12.1"),
            )])),
            _ => None,
        },
        Module::Html => Some(Value::Function(Function::Element(
            elements::element_named("html", name).unwrap_or("html.elem"),
        ))),
    }
}

pub(super) fn member_names(module: Module) -> Vec<&'static str> {
    let roots = |table: &'static [(&'static str, &'static str)]| {
        let mut names: Vec<_> = table
            .iter()
            .map(|(name, _)| name.split_once('.').map_or(*name, |(root, _)| root))
            .collect();
        names.dedup();
        names
    };
    match module {
        Module::Calc => CALC
            .iter()
            .map(|function| function.name)
            .chain(["e", "pi", "tau"])
            .collect(),
        Module::Sym => roots(SYMBOLS),
        Module::Emoji => roots(EMOJI),
        Module::Sys => vec!["version", "inputs"],
        Module::Math => elements::names_in("math")
            .chain(OPERATORS.iter().map(|(name, _)| *name))
            .chain(SPACES.iter().map(|(name, _)| *name))
            .chain(["dif", "Dif"])
            .collect(),
        Module::Std | Module::Html => Vec::new(),
    }
}

fn find(table: &[Builtin], name: &str) -> Option<Value> {
    table
        .iter()
        .find(|function| function.name == name)
        .map(|function| Value::Function(Function::Builtin(*function)))
}

fn standard(name: &str) -> Option<Value> {
    if let Some(element) = elements::element_named("", name) {
        return Some(Value::Function(Function::Element(element)));
    }
    if let Some((_, [red, green, blue])) = COLORS.iter().find(|(color, _)| *color == name) {
        return Some(Value::Color(Color::Rgb([
            red / 255.0,
            green / 255.0,
            blue / 255.0,
            1.0,
        ])));
    }
    if let Some((_, full)) = TYPES.iter().find(|(short, _)| *short == name) {
        return Some(Value::Type(full));
    }
    if let Some(function) = find(BUILTINS, name) {
        return Some(function);
    }
    Some(match name {
        "calc" => Value::Module(Module::Calc),
        "emoji" => Value::Module(Module::Emoji),
        "html" => Value::Module(Module::Html),
        "math" => Value::Module(Module::Math),
        "std" => Value::Module(Module::Std),
        "sym" => Value::Module(Module::Sym),
        "sys" => Value::Module(Module::Sys),
        "ltr" => Value::Direction("ltr"),
        "rtl" => Value::Direction("rtl"),
        "ttb" => Value::Direction("ttb"),
        "btt" => Value::Direction("btt"),
        "start" => Value::Alignment(Some(Horizontal::Start), None),
        "end" => Value::Alignment(Some(Horizontal::End), None),
        "left" => Value::Alignment(Some(Horizontal::Left), None),
        "center" => Value::Alignment(Some(Horizontal::Center), None),
        "right" => Value::Alignment(Some(Horizontal::Right), None),
        "top" => Value::Alignment(None, Some(Vertical::Top)),
        "horizon" => Value::Alignment(None, Some(Vertical::Horizon)),
        "bottom" => Value::Alignment(None, Some(Vertical::Bottom)),
        _ => return None,
    })
}

fn math_member(name: &str) -> Option<Value> {
    if let Some(element) = elements::element_named("math", name) {
        return Some(Value::Function(Function::Element(element)));
    }
    if let Some((operator, limits)) = OPERATORS.iter().find(|(operator, _)| *operator == name) {
        return Some(Value::element(
            "math.op",
            BTreeMap::from([
                ("limits".into(), Value::Bool(*limits)),
                ("text".into(), Value::str(operator)),
            ]),
        ));
    }
    if let Some((_, space)) = SPACES.iter().find(|(space, _)| *space == name) {
        return Some(Value::content(vec![Node::Text((*space).into())]));
    }
    match name {
        "dif" | "Dif" => {
            let text = if name == "dif" { "d" } else { "D" };
            Symbol::new(false, vec![(String::new(), text.to_owned())]).map(Value::Symbol)
        }
        _ => None,
    }
}

fn symbol_family(table: &[(&str, &str)], name: &str, accents: bool) -> Option<Symbol> {
    let start = table.partition_point(|(entry, _)| *entry < name);
    let variants: Vec<_> = table[start..]
        .iter()
        .take_while(|(entry, _)| entry.starts_with(name))
        .filter_map(|(entry, text)| {
            let modifiers = match entry[name.len()..].strip_prefix('.') {
                Some(modifiers) => modifiers,
                None if entry.len() == name.len() => "",
                None => return None,
            };
            Some((modifiers.to_owned(), (*text).to_owned()))
        })
        .collect();
    if name.contains('.') || variants.is_empty() {
        return None;
    }
    Symbol::new(accents && ACCENTS.contains(&name), variants)
}

/// Value of `target.name`, which may be a method.
pub(super) fn field(target: &Value, name: &str) -> Outcome<Value> {
    if let Some(name) = method_name(target, name) {
        let extent = enclosing(std::iter::once(target.extent()));
        return Ok(Value::Function(Function::Method(
            Rc::new((target.clone(), name)),
            extent,
        )));
    }
    let missing = || {
        fail(format!(
            "{} does not have a method or field {name:?}",
            target.type_name()
        ))
    };
    match target {
        Value::Dict(entries) => entries
            .iter()
            .find(|(key, _)| **key == *name)
            .map_or_else(missing, |(_, value)| Ok(value.clone())),
        Value::Module(module) => member(*module, name).map_or_else(missing, Ok),
        Value::Symbol(symbol) => symbol
            .modified(name)
            .map_or_else(missing, |symbol| Ok(Value::Symbol(symbol))),
        Value::Content(content) => content_field(content, name).map_or_else(missing, Ok),
        Value::Stroke(fields) => Ok(fields.get(name).cloned().unwrap_or(Value::Auto)),
        Value::Function(Function::Element(element)) => elements::element_named(element, name)
            .map_or_else(missing, |full| Ok(Value::Function(Function::Element(full)))),
        Value::Function(Function::Builtin(function)) => {
            let scoped = match (function.name, name) {
                ("assert", "eq") => Some(builtin("assert.eq", assert_equal as Run)),
                ("assert", "ne") => Some(builtin("assert.ne", assert_different as Run)),
                ("datetime", "today") => Some(builtin("datetime.today", today as Run)),
                _ => None,
            };
            scoped.map_or_else(missing, |function| {
                Ok(Value::Function(Function::Builtin(function)))
            })
        }
        Value::Type("string") => {
            let scoped = match name {
                "from-unicode" => builtin("str.from-unicode", from_unicode as Run),
                "to-unicode" => builtin("str.to-unicode", to_unicode as Run),
                _ => return missing(),
            };
            Ok(Value::Function(Function::Builtin(scoped)))
        }
        _ => missing(),
    }
}

pub(super) fn content_field(content: &Content, name: &str) -> Option<Value> {
    match content.as_slice() {
        [Node::Text(text)] => match name {
            "text" => Some(Value::Str(text.clone())),
            "body" => Some(Value::content(vec![Node::Raw(text.clone())])),
            "children" => Some(Value::array(vec![Value::Content(content.clone())])),
            _ => None,
        },
        [Node::Raw(text)] => (name == "text").then(|| Value::Str(text.clone())),
        [Node::Element(element)] => element
            .field(name)
            .cloned()
            .or_else(|| (name == "children").then(|| children(content))),
        _ => (name == "children").then(|| children(content)),
    }
}

fn children(nodes: &Content) -> Value {
    Value::array(
        nodes
            .iter()
            .map(|node| Value::content(vec![node.clone()]))
            .collect(),
    )
}

// Operators

pub(super) fn unary(operator: UnOp, value: Value) -> Outcome<Value> {
    Ok(match (operator, value) {
        (UnOp::Pos, value @ (Value::Int(_) | Value::Float(_) | Value::Length(_))) => value,
        (UnOp::Neg, Value::Int(value)) => Value::Int(value.checked_neg().ok_or_else(overflow)?),
        (UnOp::Neg, Value::Float(value)) => Value::Float(-value),
        (UnOp::Neg, Value::Length(value)) => Value::Length(value.scale(-1.0)),
        (UnOp::Neg, Value::Angle(value)) => Value::Angle(-value),
        (UnOp::Neg, Value::Ratio(value)) => Value::Ratio(-value),
        (UnOp::Neg, Value::Fraction(value)) => Value::Fraction(-value),
        (UnOp::Not, Value::Bool(value)) => Value::Bool(!value),
        (operator, value) => {
            return fail(format!(
                "Cannot apply '{}' to {}",
                operator.as_str(),
                value.type_name()
            ));
        }
    })
}

pub(super) fn binary(
    evaluator: &mut Evaluator,
    operator: BinOp,
    left: Value,
    right: Value,
) -> Outcome<Value> {
    use std::cmp::Ordering;
    match operator {
        BinOp::Add => return add(evaluator, left, right),
        BinOp::Sub => {
            let negated = match (&left, &right) {
                (Value::Array(items), Value::Array(removed)) => {
                    evaluator.spend(items.len().saturating_mul(removed.len()))?;
                    let kept = items
                        .iter()
                        .filter(|item| !removed.iter().any(|other| other.equals(item)));
                    return Ok(Value::array(kept.cloned().collect()));
                }
                _ => unary(UnOp::Neg, right)?,
            };
            return add(evaluator, left, negated);
        }
        BinOp::Mul => return multiply(evaluator, left, right),
        BinOp::Div => return divide(left, right),
        _ => {}
    }
    evaluator.spend(left.extent().weight().min(right.extent().weight()))?;
    Ok(Value::Bool(match operator {
        BinOp::And | BinOp::Or => match right {
            Value::Bool(value) => value,
            other => {
                return fail(format!(
                    "Cannot apply '{}' to {}",
                    operator.as_str(),
                    other.type_name()
                ));
            }
        },
        BinOp::Eq => left.equals(&right),
        BinOp::Neq => !left.equals(&right),
        BinOp::Lt => compare(evaluator, &left, &right)? == Ordering::Less,
        BinOp::Leq => compare(evaluator, &left, &right)? != Ordering::Greater,
        BinOp::Gt => compare(evaluator, &left, &right)? == Ordering::Greater,
        BinOp::Geq => compare(evaluator, &left, &right)? != Ordering::Less,
        BinOp::In => contains(evaluator, &right, &left)?,
        BinOp::NotIn => !contains(evaluator, &right, &left)?,
        _ => return fail(format!("unsupported operator {:?}", operator.as_str())),
    }))
}

pub(super) fn contains(
    evaluator: &mut Evaluator,
    collection: &Value,
    item: &Value,
) -> Outcome<bool> {
    evaluator.spend(collection.extent().weight())?;
    match collection {
        Value::Array(items) => Ok(items.iter().any(|other| other.equals(item))),
        Value::Dict(entries) => {
            let key = item.text();
            Ok(key.is_some_and(|key| entries.iter().any(|(name, _)| **name == *key)))
        }
        Value::Str(text) => match item {
            Value::Regex(pattern) => Ok(pattern.regex.is_match(&**text)),
            Value::Str(needle) => Ok(text.contains(&**needle)),
            _ => fail("not a string or regex"),
        },
        Value::Module(module) => {
            let name = item.text();
            Ok(name.is_some_and(|name| member(*module, &name).is_some()))
        }
        other => fail(format!("cannot look into {}", other.type_name())),
    }
}

pub(super) fn compare(
    evaluator: &mut Evaluator,
    left: &Value,
    right: &Value,
) -> Outcome<std::cmp::Ordering> {
    evaluator.spend(1)?;
    let order = match (left, right) {
        (Value::Int(left), Value::Int(right)) => Some(left.cmp(right)),
        (Value::Int(left), Value::Float(right)) => (*left as f64).partial_cmp(right),
        (Value::Float(left), Value::Int(right)) => left.partial_cmp(&(*right as f64)),
        (Value::Float(left), Value::Float(right))
        | (Value::Ratio(left), Value::Ratio(right))
        | (Value::Angle(left), Value::Angle(right))
        | (Value::Fraction(left), Value::Fraction(right)) => left.partial_cmp(right),
        (Value::Str(left), Value::Str(right)) => Some(left.cmp(right)),
        (Value::Bool(left), Value::Bool(right)) => Some(left.cmp(right)),
        (Value::Version(left), Value::Version(right)) => Some(left.cmp(right)),
        (Value::DateTime(left), Value::DateTime(right)) => {
            Some((left.date, left.time).cmp(&(right.date, right.time)))
        }
        (Value::Length(left), Value::Length(right)) => match (left.single(), right.single()) {
            (Some((left, unit)), Some((right, other))) if unit == other => left.partial_cmp(&right),
            (Some((left, unit)), Some((right, other))) => match (unit.points(), other.points()) {
                (Some(unit), Some(other)) => (left * unit).partial_cmp(&(right * other)),
                _ => None,
            },
            _ => None,
        },
        (Value::Array(left), Value::Array(right)) => {
            for (left, right) in left.iter().zip(right.iter()) {
                match compare(evaluator, left, right)? {
                    std::cmp::Ordering::Equal => {}
                    other => return Ok(other),
                }
            }
            Some(left.len().cmp(&right.len()))
        }
        _ => None,
    };
    order.map_or_else(
        || {
            fail(format!(
                "Can't compare {} and {}",
                left.type_name(),
                right.type_name()
            ))
        },
        Ok,
    )
}

fn as_length(value: &Value) -> Option<Length> {
    match value {
        Value::Length(length) => Some(length.clone()),
        Value::Ratio(ratio) => Some(Length(vec![(*ratio, Unit::Percent)])),
        _ => None,
    }
}

fn add(evaluator: &mut Evaluator, left: Value, right: Value) -> Outcome<Value> {
    evaluator.spend(left.size() + right.size())?;
    Ok(match (left, right) {
        (Value::None, value) | (value, Value::None) => value,
        (Value::Int(left), Value::Int(right)) => {
            Value::Int(left.checked_add(right).ok_or_else(overflow)?)
        }
        (Value::Int(int), Value::Float(float)) | (Value::Float(float), Value::Int(int)) => {
            Value::Float(int as f64 + float)
        }
        (Value::Float(left), Value::Float(right)) => Value::Float(left + right),
        (Value::Ratio(left), Value::Ratio(right)) => Value::Ratio(left + right),
        (Value::Angle(left), Value::Angle(right)) => Value::Angle(left + right),
        (Value::Fraction(left), Value::Fraction(right)) => Value::Fraction(left + right),
        (Value::Str(left), Value::Str(right)) => Value::str(&format!("{left}{right}")),
        (Value::Array(left), Value::Array(right)) => {
            Value::array(left.iter().chain(right.iter()).cloned().collect())
        }
        (Value::Dict(left), Value::Dict(right)) => {
            evaluator.spend(left.len().saturating_mul(right.len()) / 8)?;
            merge(&left, &right)
        }
        (
            Value::Alignment(horizontal, vertical),
            Value::Alignment(other_horizontal, other_vertical),
        ) => Value::Alignment(horizontal.or(other_horizontal), vertical.or(other_vertical)),
        (Value::Length(length), Value::Color(color))
        | (Value::Color(color), Value::Length(length)) => stroke_value(length, color),
        (left, right)
            if left.is_content_like()
                && right.is_content_like()
                && (matches!(left, Value::Content(_))
                    || matches!(right, Value::Content(_))
                    || matches!(left, Value::Symbol(_))
                    || matches!(right, Value::Symbol(_))) =>
        {
            let mut nodes = left.display().to_vec();
            nodes.extend(right.display().iter().cloned());
            Value::content(nodes)
        }
        (left, right) => match (as_length(&left), as_length(&right)) {
            (Some(left), Some(right)) => Value::Length(left.add(&right)),
            _ => {
                return fail(format!(
                    "Can't + {} and {}",
                    left.type_name(),
                    right.type_name()
                ));
            }
        },
    })
}

fn stroke_value(length: Length, color: Color) -> Value {
    Value::Stroke(Rc::new(BTreeMap::from([
        ("thickness".into(), Value::Length(length)),
        ("paint".into(), Value::Color(color)),
    ])))
}

fn multiply(evaluator: &mut Evaluator, left: Value, right: Value) -> Outcome<Value> {
    let (left, right) = match (&left, &right) {
        // Put the plain number second.
        (Value::Int(_) | Value::Float(_), right) if !matches!(right, Value::Int(_)) => {
            (right.clone(), left)
        }
        (Value::Ratio(_), Value::Length(_) | Value::Angle(_) | Value::Fraction(_)) => (right, left),
        _ => (left, right),
    };
    let repeat = |evaluator: &mut Evaluator| -> Outcome<usize> {
        let Value::Int(count) = right else {
            return fail(format!(
                "Can't * {} and {}",
                left.type_name(),
                right.type_name()
            ));
        };
        let count = usize::try_from(count.max(0)).unwrap_or(usize::MAX);
        evaluator.spend(left.size().saturating_mul(count))?;
        Ok(count)
    };
    if let (Value::Int(left), Value::Int(right)) = (&left, &right) {
        return Ok(Value::Int(left.checked_mul(*right).ok_or_else(overflow)?));
    }
    Ok(match &left {
        Value::Float(value) => Value::Float(value * number(&right)?),
        Value::Ratio(value) => Value::Ratio(value * number(&right)?),
        Value::Angle(value) => Value::Angle(value * number(&right)?),
        Value::Fraction(value) => Value::Fraction(value * number(&right)?),
        Value::Length(length) => Value::Length(length.scale(number(&right)?)),
        Value::Str(text) => {
            let count = repeat(evaluator)?;
            Value::str(&text.repeat(count))
        }
        Value::Array(values) => {
            let count = repeat(evaluator)?;
            Value::array(repeated(values, count))
        }
        Value::Content(nodes) => {
            let count = repeat(evaluator)?;
            Value::content(repeated(nodes, count))
        }
        _ => {
            return fail(format!(
                "Can't * {} and {}",
                left.type_name(),
                right.type_name()
            ));
        }
    })
}

fn repeated<T: Clone>(items: &[T], count: usize) -> Vec<T> {
    std::iter::repeat_n(items, count)
        .flatten()
        .cloned()
        .collect()
}

fn divide(left: Value, right: Value) -> Outcome<Value> {
    let zero =
        matches!(right, Value::Int(0)) || matches!(right, Value::Float(value) if value == 0.0);
    if zero {
        return fail(format!("Can't / {} and zero", left.type_name()));
    }
    let quotient = |value: f64| {
        if value.fract() == 0.0 && value.abs() < 1e30 {
            Value::Int(value as i128)
        } else {
            Value::Float(value)
        }
    };
    Ok(match (&left, &right) {
        (Value::Int(left), Value::Int(right)) if left % right == 0 => Value::Int(left / right),
        (Value::Int(left), Value::Int(right)) => Value::Float(*left as f64 / *right as f64),
        (Value::Int(_) | Value::Float(_), Value::Int(_) | Value::Float(_)) => {
            Value::Float(number(&left)? / number(&right)?)
        }
        (Value::Ratio(left), Value::Ratio(right)) => Value::Ratio(left / right),
        (Value::Ratio(left), Value::Int(_) | Value::Float(_)) => {
            Value::Ratio(left / number(&right)?)
        }
        (Value::Length(left), Value::Length(right)) => match (left.single(), right.single()) {
            (Some((left, unit)), Some((right, other))) if unit == other => quotient(left / right),
            (Some((left, unit)), Some((right, other))) => match (unit.points(), other.points()) {
                (Some(unit), Some(other)) => quotient(left * unit / (right * other)),
                _ => return fail("Can't / length and length"),
            },
            _ => return fail("Can't / length and length"),
        },
        // The reference converter multiplies here.
        (Value::Length(left), Value::Int(_) | Value::Float(_) | Value::Ratio(_)) => {
            Value::Length(left.scale(number(&right)?))
        }
        (Value::Fraction(left), Value::Int(_) | Value::Float(_)) => {
            Value::Fraction(left * number(&right)?)
        }
        // The reference converter inverts these.
        (Value::Angle(left), Value::Int(_) | Value::Float(_)) => {
            Value::Angle(number(&right)? / left)
        }
        (Value::Angle(left), Value::Angle(right)) => quotient(left / right),
        (Value::Fraction(left), Value::Fraction(right)) => quotient(left / right),
        _ => {
            return fail(format!(
                "Can't / {} and {}",
                left.type_name(),
                right.type_name()
            ));
        }
    })
}

// Constructors and functions

pub(super) fn construct(
    evaluator: &mut Evaluator,
    name: &'static str,
    arguments: Arguments,
) -> Outcome<Value> {
    Ok(match name {
        "integer" => Value::Int(integer(first(&arguments)?)?),
        "float" => Value::Float(number(first(&arguments)?)?),
        "string" => {
            let value = first(&arguments)?;
            if let (Value::Int(number), Some(base)) = (value, arguments.named("base")) {
                return radix(*number, integer(base)?);
            }
            Value::str(&value.text().unwrap_or_else(|| value.repr()))
        }
        "label" => match first(&arguments)?.text() {
            Some(name) => Value::Label(name.as_str().into()),
            None => return fail("label name must be a string"),
        },
        "regex" => {
            let Some(source) = first(&arguments)?.text() else {
                return fail("pattern must be a string");
            };
            evaluator.spend(source.len().saturating_mul(16) + 1000)?;
            Value::Regex(Rc::new(pattern(&source)?))
        }
        "symbol" => {
            let mut variants = Vec::new();
            for argument in &arguments.positional {
                match argument {
                    Value::Str(text) => variants.push((String::new(), text.to_string())),
                    Value::Array(pair) => match pair.as_slice() {
                        [Value::Str(name), Value::Str(text)] => {
                            variants.push((name.to_string(), text.to_string()));
                        }
                        _ => return fail("symbol variants are pairs of strings"),
                    },
                    _ => return fail("symbol variants are strings"),
                }
            }
            match Symbol::new(false, variants) {
                Some(symbol) => Value::Symbol(symbol),
                None => return fail("a symbol needs at least one variant"),
            }
        }
        "dictionary" => match first(&arguments)? {
            Value::Module(module) => Value::Module(*module),
            Value::Dict(entries) => Value::Dict(entries.clone()),
            other => {
                return fail(format!(
                    "cannot convert {} to dictionary",
                    other.type_name()
                ));
            }
        },
        "version" => {
            let mut parts = Vec::new();
            for argument in &arguments.positional {
                match argument {
                    Value::Array(more) => {
                        evaluator.spend(more.len())?;
                        for part in more.iter() {
                            parts.push(integer(part)?);
                        }
                    }
                    part => parts.push(integer(part)?),
                }
            }
            Value::Version(Rc::new(parts))
        }
        "bytes" => match first(&arguments)? {
            Value::Str(text) => Value::Bytes(Rc::new(text.as_bytes().to_vec())),
            Value::Bytes(bytes) => Value::Bytes(bytes.clone()),
            Value::Array(values) => {
                let mut bytes = Vec::with_capacity(values.len());
                for value in values.iter() {
                    match u8::try_from(integer(value)?) {
                        Ok(byte) => bytes.push(byte),
                        Err(_) => return fail("byte is out of range"),
                    }
                }
                Value::Bytes(Rc::new(bytes))
            }
            _ => return fail("cannot convert to bytes"),
        },
        "stroke" => {
            let mut fields = BTreeMap::new();
            for argument in &arguments.positional {
                match argument {
                    Value::Length(_) => fields.insert(Rc::from("thickness"), argument.clone()),
                    Value::Color(_) => fields.insert(Rc::from("paint"), argument.clone()),
                    Value::Stroke(stroke) => {
                        fields.extend(
                            stroke
                                .iter()
                                .map(|(key, value)| (key.clone(), value.clone())),
                        );
                        None
                    }
                    _ => return fail("cannot convert to stroke"),
                };
            }
            fields.extend(arguments.named);
            Value::Stroke(Rc::new(fields))
        }
        name => return fail(format!("No constructor defined for type {name}")),
    })
}

pub(super) fn pattern(source: &str) -> Outcome<Pattern> {
    if source.len() > PATTERN_BYTES {
        return fail("regular expression is too long");
    }
    let limits = regex_automata::meta::Config::new()
        .nfa_size_limit(Some(PATTERN_MEMORY))
        .onepass_size_limit(Some(PATTERN_MEMORY))
        .dfa_size_limit(Some(PATTERN_MEMORY))
        .hybrid_cache_capacity(PATTERN_MEMORY);
    regex_automata::meta::Regex::builder()
        .configure(limits)
        .build(source)
        .map(|regex| Pattern {
            source: source.into(),
            regex,
        })
        .or_else(|error| fail(format!("invalid regular expression: {error}")))
}

fn radix(number: i128, base: i128) -> Outcome<Value> {
    let Some(base) = u32::try_from(base)
        .ok()
        .filter(|base| (2..=36).contains(base))
    else {
        return fail("base must be between 2 and 36");
    };
    let mut rest = number.unsigned_abs();
    let mut digits = Vec::new();
    loop {
        let digit = (rest % u128::from(base)) as u32;
        digits.push(
            char::from_digit(digit, base)
                .unwrap_or('0')
                .to_ascii_uppercase(),
        );
        rest /= u128::from(base);
        if rest == 0 {
            break;
        }
    }
    if number < 0 {
        digits.push('-');
    }
    let text: String = digits.iter().rev().collect();
    Ok(Value::str(&text))
}

fn assert(_: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    if matches!(first(&arguments)?, Value::Bool(true)) {
        return Ok(Value::None);
    }
    fail(
        arguments
            .named("message")
            .and_then(Value::text)
            .unwrap_or_else(|| "Assertion failed".to_owned()),
    )
}

fn assert_equal(_: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    if nth(&arguments, 0)?.equals(nth(&arguments, 1)?) {
        Ok(Value::None)
    } else {
        fail("Assertion failed")
    }
}

fn assert_different(_: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    if nth(&arguments, 0)?.equals(nth(&arguments, 1)?) {
        fail("Assertion failed")
    } else {
        Ok(Value::None)
    }
}

fn panic(_: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let values: Vec<_> = arguments.positional.iter().map(Value::repr).collect();
    fail(format!("panicked with: {}", values.join(", ")))
}

fn denied_file(_: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    deny_read(arguments.positional.first())
}

fn deny_read<T>(source: Option<&Value>) -> Outcome<T> {
    let message = format!(
        "unsupported or unsafe Typst syntax: reading {} is not allowed",
        source.map(Value::repr).unwrap_or_default()
    );
    match source {
        Some(source) => deny_path(source, message),
        None => fail(message),
    }
}

fn data(arguments: Arguments) -> Outcome<Rc<Vec<u8>>> {
    match arguments.positional.first() {
        Some(Value::Bytes(bytes)) => Ok(bytes.clone()),
        source => deny_read(source),
    }
}

fn json(evaluator: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let bytes = data(arguments)?;
    evaluator.spend(bytes.len())?;
    match serde_json::from_slice(&bytes) {
        Ok(value) => Ok(from_json(value)),
        Err(error) => fail(format!("json: {error}")),
    }
}

fn yaml(evaluator: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let bytes = data(arguments)?;
    evaluator.spend(bytes.len())?;
    match serde_yaml::from_slice(&bytes) {
        Ok(value) => Ok(from_json(value)),
        Err(error) => fail(format!("yaml: {error}")),
    }
}

fn from_json(value: serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::None,
        serde_json::Value::Bool(value) => Value::Bool(value),
        serde_json::Value::Number(number) => match number.as_i64() {
            Some(value) => Value::Int(value.into()),
            None => {
                let value = number.as_f64().unwrap_or(f64::NAN);
                if value.fract() == 0.0 && value.abs() < 1e18 {
                    Value::Int(value as i128)
                } else {
                    Value::Float(value)
                }
            }
        },
        serde_json::Value::String(text) => Value::str(&text),
        serde_json::Value::Array(values) => {
            Value::array(values.into_iter().map(from_json).collect())
        }
        serde_json::Value::Object(entries) => {
            let mut entries: Vec<(Rc<str>, Value)> = entries
                .into_iter()
                .map(|(key, value)| (key.as_str().into(), from_json(value)))
                .collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            Value::dict(entries)
        }
    }
}

fn eval(evaluator: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let Some(source) = first(&arguments)?.text() else {
        return fail("eval: source must be a string");
    };
    let mode = arguments.named("mode").and_then(Value::text);
    let scope = match arguments.named("scope") {
        Some(Value::Dict(entries)) => entries.to_vec(),
        _ => Vec::new(),
    };
    evaluator.evaluate_source(&source, mode.as_deref().unwrap_or("code"), scope)
}

fn repr(evaluator: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let value = first(&arguments)?;
    evaluator.spend(value.extent().weight())?;
    Ok(Value::str(&value.repr()))
}

fn type_of(_: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    Ok(Value::Type(first(&arguments)?.type_name()))
}

fn style(evaluator: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let Value::Function(function) = first(&arguments)?.clone() else {
        return fail("style needs a function");
    };
    let styles = Arguments {
        positional: vec![Value::dict(Vec::new())],
        named: Vec::new(),
    };
    evaluator.call(&function, styles)
}

fn measure(_: &mut Evaluator, _: Arguments) -> Outcome<Value> {
    let size = Value::Length(Length(vec![(1.0, Unit::Em)]));
    Ok(Value::dict(vec![
        ("width".into(), size.clone()),
        ("height".into(), size),
    ]))
}

fn lorem(evaluator: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let count = usize::try_from(integer(first(&arguments)?)?).unwrap_or(0);
    evaluator.spend(count)?;
    let words: Vec<_> = LOREM.split(' ').cycle().take(count).collect();
    Ok(Value::str(&words.join(" ")))
}

fn upper(evaluator: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    change_case(evaluator, &arguments, str::to_uppercase)
}

fn lower(evaluator: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    change_case(evaluator, &arguments, str::to_lowercase)
}

fn change_case(
    evaluator: &mut Evaluator,
    arguments: &Arguments,
    change: fn(&str) -> String,
) -> Outcome<Value> {
    let value = first(arguments)?;
    evaluator.spend(value.extent().weight())?;
    Ok(match value {
        Value::Str(text) => Value::str(&change(text)),
        value => Value::Content(map_text(&value.display(), change)),
    })
}

fn map_text(source: &Content, change: fn(&str) -> String) -> Content {
    content(
        source
            .iter()
            .map(|node| match node {
                Node::Text(text) => Node::Text(change(text).into()),
                Node::Raw(text) => Node::Raw(change(text).into()),
                Node::Label(_) => node.clone(),
                Node::Element(element) if element.name == "raw" => node.clone(),
                Node::Element(element) => Node::Element(Element::new(
                    element.name,
                    element
                        .fields()
                        .iter()
                        .map(|(name, value)| (name.clone(), map_value(value, change)))
                        .collect(),
                )),
            })
            .collect(),
    )
}

fn map_value(value: &Value, change: fn(&str) -> String) -> Value {
    match value {
        Value::Content(body) => Value::Content(map_text(body, change)),
        Value::Array(values) => Value::Array(array(
            values
                .iter()
                .map(|value| map_value(value, change))
                .collect(),
        )),
        other => other.clone(),
    }
}

fn range(evaluator: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let first = integer(first(&arguments)?)?;
    let (start, end) = match arguments.positional.get(1) {
        Some(end) => (first, integer(end)?),
        None => (0, first),
    };
    let step = match arguments.named("step") {
        Some(step) => integer(step)?,
        None => 1,
    };
    if step == 0 {
        return fail("range step must not be zero");
    }
    let mut values = Vec::new();
    let mut current = start;
    while (step > 0 && current < end) || (step < 0 && current > end) {
        evaluator.spend(8)?;
        values.push(Value::Int(current));
        current = current.checked_add(step).ok_or_else(overflow)?;
    }
    Ok(Value::array(values))
}

fn from_unicode(_: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let code = integer(first(&arguments)?)?;
    match u32::try_from(code).ok().and_then(char::from_u32) {
        Some(character) => Ok(Value::str(&character.to_string())),
        None => fail("not a Unicode code point"),
    }
}

fn to_unicode(_: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    match first(&arguments)?
        .text()
        .and_then(|text| text.chars().next())
    {
        Some(character) => Ok(Value::Int(u32::from(character).into())),
        None => fail("expected a character"),
    }
}

fn counter(evaluator: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let name: Rc<str> = match first(&arguments)? {
        Value::Str(name) => name.clone(),
        Value::Label(name) => format!("<{name}>").into(),
        Value::Function(Function::Element(name)) => format!("func {name}").into(),
        Value::Function(Function::Where(selector)) => match &**selector {
            Selector::Element(name, _) => format!("func {name}").into(),
            _ => return fail("not a counter"),
        },
        other => return fail(format!("{} is not a counter", other.type_name())),
    };
    evaluator.spend(evaluator.counters.len() / 8)?;
    evaluator.counters.entry(name.clone()).or_insert(0);
    Ok(Value::Counter(name))
}

fn channel(value: &Value) -> Outcome<f64> {
    match value {
        Value::Int(value) => Ok(*value as f64 / 255.0),
        value => number(value),
    }
}

fn rgb(_: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    if let Value::Color(color) = first(&arguments)? {
        return Ok(Value::Color(color.clone()));
    }
    if let Value::Str(text) = first(&arguments)? {
        let digits: Option<Vec<_>> = text
            .trim_start_matches('#')
            .chars()
            .map(|digit| digit.to_digit(16).map(f64::from))
            .collect();
        let channels: Vec<_> = match digits {
            Some(digits) if matches!(digits.len(), 3 | 4) => {
                digits.iter().map(|digit| digit * 17.0 / 255.0).collect()
            }
            Some(digits) if matches!(digits.len(), 6 | 8) => digits
                .chunks(2)
                .map(|pair| (pair[0] * 16.0 + pair[1]) / 255.0)
                .collect(),
            _ => return fail(format!("could not parse color {text:?}")),
        };
        return Ok(Value::Color(Color::Rgb([
            channels[0],
            channels[1],
            channels[2],
            channels.get(3).copied().unwrap_or(1.0),
        ])));
    }
    Ok(Value::Color(Color::Rgb([
        channel(nth(&arguments, 0)?)?,
        channel(nth(&arguments, 1)?)?,
        channel(nth(&arguments, 2)?)?,
        match arguments.positional.get(3) {
            Some(alpha) => channel(alpha)?,
            None => 1.0,
        },
    ])))
}

fn cmyk(_: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let mut channels = [0.0; 4];
    for (index, channel) in channels.iter_mut().enumerate() {
        *channel = number(nth(&arguments, index)?)?;
    }
    Ok(Value::Color(Color::Cmyk(channels)))
}

fn luma(_: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    Ok(Value::Color(Color::Luma(number(first(&arguments)?)?)))
}

fn datetime(_: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let part = |name: &str| arguments.named(name).map(integer).transpose();
    let small = |value: Option<i128>, highest: u8| match value {
        None => Ok(None),
        Some(value) => match u8::try_from(value) {
            Ok(value) if value <= highest => Ok(Some(value)),
            _ => fail("date or time is invalid"),
        },
    };
    let date = match (
        part("year")?,
        small(part("month")?, 12)?,
        small(part("day")?, 31)?,
    ) {
        (Some(year), Some(month), Some(day))
            if month > 0 && day > 0 && (-9999..=9999).contains(&year) =>
        {
            Some((year as i64, month, day))
        }
        _ => None,
    };
    let time = match (
        small(part("hour")?, 23)?,
        small(part("minute")?, 59)?,
        small(part("second")?, 60)?,
    ) {
        (Some(hour), Some(minute), Some(second)) => Some((hour, minute, second)),
        _ => None,
    };
    Ok(Value::DateTime(DateTime { date, time }))
}

fn today(_: &mut Evaluator, _: Arguments) -> Outcome<Value> {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() / 86_400);
    Ok(Value::DateTime(DateTime {
        date: Some(super::methods::civil_date(days as i64)),
        time: None,
    }))
}

fn numbering(evaluator: &mut Evaluator, arguments: Arguments) -> Outcome<Value> {
    let mut numbers = Vec::new();
    for value in arguments.positional.iter().skip(1) {
        numbers.push(integer(value)?);
    }
    evaluator.spend(numbers.len())?;
    let body = apply_numbering(evaluator, first(&arguments)?, &numbers)?;
    Ok(Value::element(
        "numbering",
        BTreeMap::from([
            ("body".into(), body),
            ("numbering".into(), first(&arguments)?.clone()),
            (
                "numbers".into(),
                Value::array(numbers.into_iter().map(Value::Int).collect()),
            ),
        ]),
    ))
}

/// Number text for a pattern. The whole pattern is repeated for each number.
fn apply_numbering(evaluator: &mut Evaluator, pattern: &Value, numbers: &[i128]) -> Outcome<Value> {
    if let Value::Function(function) = pattern {
        let arguments = Arguments {
            positional: numbers.iter().copied().map(Value::Int).collect(),
            named: Vec::new(),
        };
        return evaluator.call(function, arguments);
    }
    let Some(pattern) = pattern.text() else {
        return fail("numbering must be a string or function");
    };
    let mut output = String::new();
    for number in numbers {
        for character in pattern.chars() {
            match character {
                '1' => output.push_str(&number.to_string()),
                'a' | 'A' => {
                    let index = (number - 1).rem_euclid(26) as u8;
                    let letter = char::from(b'a' + index);
                    output.push(if character == 'A' {
                        letter.to_ascii_uppercase()
                    } else {
                        letter
                    });
                }
                'i' | 'I' => {
                    let numeral = roman(*number);
                    output.push_str(&if character == 'i' {
                        numeral.to_lowercase()
                    } else {
                        numeral
                    });
                }
                '*' => {
                    const MARKS: [char; 6] = ['*', '†', '‡', '§', '¶', '‖'];
                    let index = (number - 1).max(0) as usize;
                    output.push(MARKS[index % MARKS.len()]);
                }
                other => output.push(other),
            }
        }
        evaluator.spend(output.len() / 16)?;
    }
    Ok(Value::str(&output))
}

fn roman(number: i128) -> String {
    const NUMERALS: [(i128, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    if !(1..4000).contains(&number) {
        return "?".to_owned();
    }
    let mut rest = number;
    let mut output = String::new();
    for (value, numeral) in NUMERALS {
        while rest >= value {
            output.push_str(numeral);
            rest -= value;
        }
    }
    output
}

impl Evaluator {
    /// Charge for visiting everything inside a value. Displaying content is
    /// free because its nodes are shared.
    pub(super) fn measure(&mut self, value: &Value) -> Outcome<()> {
        match value {
            Value::Content(content) => self.spend(content.len()),
            value => self.spend(value.extent().weight()),
        }
    }
}

/// The items of an array-like argument.
pub(super) fn array_argument(arguments: &Arguments, index: usize) -> Outcome<Vec<Value>> {
    Ok(items(nth(arguments, index)?)?.to_vec())
}
