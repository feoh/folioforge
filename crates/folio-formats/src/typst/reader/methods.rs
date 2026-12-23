//! Methods of built-in types.
use super::eval::{Evaluator, Outcome, fail};
use super::functions::{array_argument, compare, contains, content_field, first, integer, nth};
use super::show::Selector;
use super::value::{
    Arguments, Color, DateTime, Function, Horizontal, Node, Pattern, Value, display_datetime,
    enclosing,
};
use std::cmp::Ordering;
use std::rc::Rc;

/// Methods that change the variable they are called on.
pub(super) const MUTATING: &[&str] = &["push", "pop", "insert", "remove"];

const ARRAY: &[&str] = &[
    "all",
    "any",
    "at",
    "contains",
    "dedup",
    "enumerate",
    "filter",
    "find",
    "first",
    "flatten",
    "fold",
    "insert",
    "intersperse",
    "join",
    "last",
    "len",
    "map",
    "pop",
    "position",
    "product",
    "push",
    "reduce",
    "remove",
    "rev",
    "slice",
    "sorted",
    "split",
    "sum",
    "to-dict",
    "windows",
    "zip",
];
const STRING: &[&str] = &[
    "at",
    "clusters",
    "codepoints",
    "contains",
    "ends-with",
    "find",
    "first",
    "last",
    "len",
    "match",
    "matches",
    "position",
    "replace",
    "rev",
    "slice",
    "split",
    "starts-with",
    "trim",
];
const DICTIONARY: &[&str] = &[
    "at", "filter", "insert", "keys", "len", "map", "pairs", "remove", "values",
];
const CONTENT: &[&str] = &["at", "fields", "func", "has"];
const COLOR: &[&str] = &["darken", "lighten", "negate"];
const COUNTER: &[&str] = &["display", "step", "update"];
const DATETIME: &[&str] = &[
    "day", "display", "hour", "minute", "month", "second", "weekday", "year",
];

/// The method's static name, if the value has it.
pub(super) fn method_name(target: &Value, name: &str) -> Option<&'static str> {
    let names = match target {
        Value::Array(_) => ARRAY,
        Value::Str(_) => STRING,
        Value::Dict(_) => DICTIONARY,
        Value::Content(_) => CONTENT,
        Value::Color(_) => COLOR,
        Value::Counter(_) => COUNTER,
        Value::DateTime(_) => DATETIME,
        Value::Version(_) => &["at"],
        Value::Function(Function::Where(_)) => &["and", "or"],
        Value::Function(_) => &["where", "with"],
        Value::Arguments(..) => &["at", "named", "pos"],
        _ => return None,
    };
    names.iter().copied().find(|method| *method == name)
}

pub(super) fn method(
    evaluator: &mut Evaluator,
    target: &Value,
    name: &'static str,
    arguments: Arguments,
) -> Outcome<Value> {
    evaluator.spend(target.size())?;
    for argument in &arguments.positional {
        evaluator.spend(argument.extent().weight())?;
    }
    match target {
        Value::Array(items) => array_method(evaluator, target, items, name, &arguments),
        Value::Str(text) => string_method(evaluator, text, name, &arguments),
        Value::Dict(entries) => dictionary_method(evaluator, target, entries, name, &arguments),
        Value::Content(content) => content_method(content, name, &arguments),
        Value::Color(color) => color_method(color, name, &arguments),
        Value::Counter(counter) => counter_method(evaluator, counter, name, &arguments),
        Value::DateTime(value) => datetime_method(value, name, &arguments),
        Value::Version(parts) => {
            let index = integer(first(&arguments)?)?;
            let part = position(index, parts.len()).and_then(|index| parts.get(index));
            Ok(Value::Int(part.copied().unwrap_or(0)))
        }
        Value::Function(function) => function_method(function, name, arguments),
        Value::Arguments(own, _) => match name {
            "pos" => Ok(Value::array(own.positional.clone())),
            "named" => Ok(Value::dict(own.named.clone())),
            _ => {
                let found = match first(&arguments)? {
                    Value::Int(index) => position(*index, own.positional.len())
                        .and_then(|index| own.positional.get(index)),
                    key => key.text().and_then(|key| own.named(&key)),
                };
                or_default(found.cloned(), &arguments)
            }
        },
        other => fail(format!("{} has no method {name:?}", other.type_name())),
    }
}

/// Offset into a sequence, counting from the end when negative.
pub(super) fn position(index: i128, length: usize) -> Option<usize> {
    let index = if index < 0 {
        index + length as i128
    } else {
        index
    };
    usize::try_from(index).ok().filter(|index| *index <= length)
}

fn or_default(found: Option<Value>, arguments: &Arguments) -> Outcome<Value> {
    Ok(found
        .or_else(|| arguments.named("default").cloned())
        .unwrap_or(Value::None))
}

fn function(arguments: &Arguments, index: usize) -> Outcome<Function> {
    match nth(arguments, index)? {
        Value::Function(function) => Ok(function.clone()),
        other => fail(format!("{} is not a function", other.type_name())),
    }
}

fn apply(evaluator: &mut Evaluator, function: &Function, values: Vec<Value>) -> Outcome<Value> {
    evaluator.call(
        function,
        Arguments {
            positional: values,
            named: Vec::new(),
        },
    )
}

fn test(evaluator: &mut Evaluator, function: &Function, value: &Value) -> Outcome<bool> {
    match apply(evaluator, function, vec![value.clone()])? {
        Value::Bool(value) => Ok(value),
        other => fail(format!("test returned {}, not boolean", other.type_name())),
    }
}

/// Bounds given as a start and an end or count.
fn bounds(arguments: &Arguments, length: usize) -> Outcome<std::ops::Range<usize>> {
    let start = position(integer(first(arguments)?)?, length);
    let end = match (arguments.positional.get(1), arguments.named("count")) {
        (Some(Value::None) | None, None) => Some(length),
        (Some(end), _) => position(integer(end)?, length),
        (None, Some(count)) => match (start, integer(count)?) {
            (Some(start), count) => position(start as i128 + count.max(0), length),
            _ => None,
        },
    };
    match (start, end) {
        (Some(start), Some(end)) => Ok(start..end.max(start)),
        _ => fail("slice is out of bounds"),
    }
}

fn array_method(
    evaluator: &mut Evaluator,
    target: &Value,
    items: &[Value],
    name: &str,
    arguments: &Arguments,
) -> Outcome<Value> {
    if matches!(name, "contains" | "dedup" | "split" | "sorted" | "join") {
        evaluator.spend(target.extent().weight())?;
    }
    Ok(match name {
        "len" => Value::Int(items.len() as i128),
        "first" | "last" => {
            let item = if name == "first" {
                items.first()
            } else {
                items.last()
            };
            match item.or_else(|| arguments.named("default")) {
                Some(item) => item.clone(),
                None => return fail("empty array"),
            }
        }
        "at" => {
            let index = position(integer(first(arguments)?)?, items.len());
            return or_default(index.and_then(|index| items.get(index)).cloned(), arguments);
        }
        "slice" => Value::array(items[bounds(arguments, items.len())?].to_vec()),
        "contains" => Value::Bool(contains(evaluator, target, first(arguments)?)?),
        "map" => {
            let function = function(arguments, 0)?;
            let mut output = Vec::with_capacity(items.len());
            for item in items {
                output.push(apply(evaluator, &function, vec![item.clone()])?);
            }
            Value::array(output)
        }
        "filter" => {
            let function = function(arguments, 0)?;
            let mut output = Vec::new();
            for item in items {
                if test(evaluator, &function, item)? {
                    output.push(item.clone());
                }
            }
            Value::array(output)
        }
        "find" | "position" | "any" | "all" => {
            let function = function(arguments, 0)?;
            let wanted = name != "all";
            for (index, item) in items.iter().enumerate() {
                if test(evaluator, &function, item)? == wanted {
                    return Ok(match name {
                        "find" => item.clone(),
                        "position" => Value::Int(index as i128),
                        _ => Value::Bool(wanted),
                    });
                }
            }
            match name {
                "any" | "all" => Value::Bool(!wanted),
                _ => Value::None,
            }
        }
        "fold" | "reduce" => {
            let (mut result, function, rest) = if name == "fold" {
                (first(arguments)?.clone(), function(arguments, 1)?, items)
            } else {
                match items.split_first() {
                    Some((head, rest)) => (head.clone(), function(arguments, 0)?, rest),
                    None => return Ok(Value::None),
                }
            };
            for item in rest {
                result = apply(evaluator, &function, vec![result, item.clone()])?;
            }
            result
        }
        "sum" | "product" => {
            let mut values = items.iter().cloned();
            let Some(mut total) = values.next() else {
                return match arguments.named("default") {
                    Some(value) => Ok(value.clone()),
                    None => fail(format!("{name} of empty array with no default value")),
                };
            };
            let operator = if name == "sum" {
                typst_syntax::ast::BinOp::Add
            } else {
                typst_syntax::ast::BinOp::Mul
            };
            for value in values {
                total = super::functions::binary(evaluator, operator, total, value)?;
            }
            total
        }
        "rev" => Value::array(items.iter().rev().cloned().collect()),
        "enumerate" => Value::array(
            items
                .iter()
                .enumerate()
                .map(|(index, item)| Value::array(vec![Value::Int(index as i128), item.clone()]))
                .collect(),
        ),
        "zip" => {
            let mut others = Vec::new();
            for index in 0..arguments.positional.len() {
                others.push(array_argument(arguments, index)?);
            }
            let length = others
                .iter()
                .map(Vec::len)
                .chain([items.len()])
                .min()
                .unwrap_or(0);
            evaluator.spend(length.saturating_mul(others.len()))?;
            Value::array(
                (0..length)
                    .map(|index| {
                        let row = others.iter().map(|other| other[index].clone());
                        Value::array(std::iter::once(items[index].clone()).chain(row).collect())
                    })
                    .collect(),
            )
        }
        "flatten" => {
            let mut output = Vec::new();
            flatten(evaluator, items, &mut output)?;
            Value::array(output)
        }
        "intersperse" => {
            let separator = arguments.positional.first().unwrap_or(&Value::None);
            let mut output = Vec::with_capacity(items.len() * 2);
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.push(separator.clone());
                }
                output.push(item.clone());
            }
            Value::array(output)
        }
        "join" => {
            let separator = arguments.positional.first().unwrap_or(&Value::None);
            let last = arguments.named("last").unwrap_or(separator);
            let mut output = Value::None;
            let mut built = Vec::with_capacity(items.len() * 2);
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    built.push(if index + 1 == items.len() {
                        last.clone()
                    } else {
                        separator.clone()
                    });
                }
                built.push(item.clone());
            }
            if built
                .iter()
                .all(|value| matches!(value, Value::Str(_) | Value::None))
            {
                let text: String = built.iter().filter_map(Value::text).collect();
                evaluator.spend(text.len() / 16)?;
                return Ok(if items.is_empty() {
                    Value::None
                } else {
                    Value::str(&text)
                });
            }
            if built.iter().all(Value::is_content_like) {
                let mut nodes = Vec::new();
                for value in &built {
                    evaluator.spend(value.size())?;
                    nodes.extend(value.display().iter().cloned());
                }
                return Ok(Value::content(nodes));
            }
            for value in built {
                output = evaluator.join(output, value)?;
            }
            output
        }
        "sorted" => {
            let mut keyed = Vec::with_capacity(items.len());
            for item in items {
                let key = match arguments.named("key") {
                    Some(Value::Function(function)) => {
                        apply(evaluator, function, vec![item.clone()])?
                    }
                    _ => item.clone(),
                };
                keyed.push((key, item.clone()));
            }
            let mut failure = None;
            keyed.sort_by(|left, right| {
                compare(evaluator, &left.0, &right.0).unwrap_or_else(|error| {
                    failure.get_or_insert(error);
                    Ordering::Equal
                })
            });
            if let Some(failure) = failure {
                return Err(failure);
            }
            Value::array(keyed.into_iter().map(|(_, item)| item).collect())
        }
        "dedup" => {
            evaluator.spend(items.len().saturating_mul(items.len()) / 4)?;
            let mut output: Vec<Value> = Vec::new();
            for item in items {
                if !output.iter().any(|other| other.equals(item)) {
                    output.push(item.clone());
                }
            }
            Value::array(output)
        }
        "split" => {
            let separator = arguments.positional.first().unwrap_or(&Value::None);
            Value::array(
                items
                    .split(|item| item.equals(separator))
                    .map(|part| Value::array(part.to_vec()))
                    .collect(),
            )
        }
        "windows" => {
            let size = usize::try_from(integer(first(arguments)?)?).unwrap_or(0);
            if size == 0 {
                return fail("window size must be positive");
            }
            evaluator.spend(items.len().saturating_mul(size.min(items.len())))?;
            Value::array(
                items
                    .windows(size)
                    .map(|window| Value::array(window.to_vec()))
                    .collect(),
            )
        }
        "to-dict" => {
            let mut entries: Vec<(Rc<str>, Value)> = Vec::new();
            for item in items {
                match item {
                    Value::Array(pair) if pair.len() == 2 => {
                        let Some(key) = pair[0].text() else {
                            return fail("dictionary keys must be strings");
                        };
                        entries.push((key.as_str().into(), pair[1].clone()));
                    }
                    other => {
                        return fail(format!("Could not convert {} to array", other.type_name()));
                    }
                }
            }
            evaluator.spend(entries.len().saturating_mul(entries.len()) / 8)?;
            super::eval::merge(&[], &entries)
        }
        name => {
            // On a value that is not a variable, only the result is visible.
            let mut copy = target.clone();
            return mutate(evaluator, &mut copy, name, arguments.clone());
        }
    })
}

fn flatten(evaluator: &mut Evaluator, items: &[Value], output: &mut Vec<Value>) -> Outcome<()> {
    evaluator.spend(items.len())?;
    for item in items {
        match item {
            Value::Array(inner) => flatten(evaluator, inner, output)?,
            item => output.push(item.clone()),
        }
    }
    Ok(())
}

/// Run a method that changes its target.
pub(super) fn mutate(
    evaluator: &mut Evaluator,
    target: &mut Value,
    name: &str,
    arguments: Arguments,
) -> Outcome<Value> {
    evaluator.spend(target.size() / 4)?;
    match target {
        Value::Array(items) => {
            let mut items = items.to_vec();
            let result = match name {
                "push" => {
                    items.push(first(&arguments)?.clone());
                    Value::None
                }
                "pop" => match items.pop() {
                    Some(item) => item,
                    None => return fail("empty array"),
                },
                "insert" => {
                    let index = position(integer(first(&arguments)?)?, items.len());
                    match index {
                        Some(index) => items.insert(index, nth(&arguments, 1)?.clone()),
                        None => return fail("array index out of bounds"),
                    }
                    Value::None
                }
                "remove" => {
                    let index = position(integer(first(&arguments)?)?, items.len());
                    match index.filter(|index| *index < items.len()) {
                        Some(index) => items.remove(index),
                        None => return fail("array index out of bounds"),
                    }
                }
                name => return fail(format!("array has no method {name:?}")),
            };
            *target = Value::array(items);
            Ok(result)
        }
        Value::Dict(entries) => {
            let mut entries = entries.to_vec();
            let Some(key) = first(&arguments)?.text() else {
                return fail("dictionary keys must be strings");
            };
            let index = entries.iter().position(|(name, _)| **name == *key);
            let result = match name {
                "insert" => {
                    let value = nth(&arguments, 1)?.clone();
                    match index {
                        Some(index) => entries[index].1 = value,
                        None => entries.push((key.as_str().into(), value)),
                    }
                    Value::None
                }
                "remove" => match index {
                    Some(index) => entries.remove(index).1,
                    None => return or_default(None, &arguments),
                },
                name => return fail(format!("dictionary has no method {name:?}")),
            };
            *target = Value::dict(entries);
            Ok(result)
        }
        other => fail(format!("{} has no method {name:?}", other.type_name())),
    }
}

fn dictionary_method(
    evaluator: &mut Evaluator,
    target: &Value,
    entries: &[(Rc<str>, Value)],
    name: &str,
    arguments: &Arguments,
) -> Outcome<Value> {
    Ok(match name {
        "len" => Value::Int(entries.len() as i128),
        "keys" => Value::array(
            entries
                .iter()
                .map(|(key, _)| Value::Str(key.clone()))
                .collect(),
        ),
        "values" => Value::array(entries.iter().map(|(_, value)| value.clone()).collect()),
        "pairs" => Value::array(
            entries
                .iter()
                .map(|(key, value)| Value::array(vec![Value::Str(key.clone()), value.clone()]))
                .collect(),
        ),
        "at" => {
            let Some(key) = first(arguments)?.text() else {
                return fail("not a string or content value");
            };
            let found = entries.iter().find(|(name, _)| **name == *key);
            return or_default(found.map(|(_, value)| value.clone()), arguments);
        }
        "filter" | "map" => {
            let function = function(arguments, 0)?;
            let mut output = Vec::new();
            let mut mapped = Vec::new();
            for (key, value) in entries {
                let result = apply(
                    evaluator,
                    &function,
                    vec![Value::Str(key.clone()), value.clone()],
                )?;
                if name == "map" {
                    mapped.push(result);
                } else if matches!(result, Value::Bool(true)) {
                    output.push((key.clone(), value.clone()));
                }
            }
            if name == "map" {
                Value::array(mapped)
            } else {
                Value::dict(output)
            }
        }
        name => {
            let mut copy = target.clone();
            return mutate(evaluator, &mut copy, name, arguments.clone());
        }
    })
}

pub(super) fn clusters(text: &str) -> Vec<Value> {
    text.chars()
        .map(|character| Value::str(&character.to_string()))
        .collect()
}

/// A string method's pattern: literal text or a regular expression.
enum Needle {
    Text(Rc<str>),
    Regex(Rc<Pattern>),
}

struct Found {
    range: std::ops::Range<usize>,
    captures: Vec<Value>,
}

impl Needle {
    fn new(value: &Value) -> Outcome<Self> {
        match value {
            Value::Str(text) => Ok(Self::Text(text.clone())),
            Value::Symbol(symbol) => Ok(Self::Text(symbol.text.clone())),
            Value::Regex(pattern) => Ok(Self::Regex(pattern.clone())),
            _ => fail("not a string or regex"),
        }
    }

    fn all(&self, evaluator: &mut Evaluator, text: &str) -> Outcome<Vec<Found>> {
        evaluator.spend(text.len() / 4)?;
        let found: Vec<_> = match self {
            Self::Text(needle) => text
                .match_indices(&**needle)
                .map(|(start, found)| Found {
                    range: start..start + found.len(),
                    captures: Vec::new(),
                })
                .collect(),
            Self::Regex(pattern) => pattern
                .regex
                .captures_iter(text)
                .filter_map(|captures| {
                    let whole = captures.get_match()?;
                    Some(Found {
                        range: whole.range(),
                        captures: (1..captures.group_len())
                            .map(|index| match captures.get_group(index) {
                                Some(span) => Value::str(&text[span.range()]),
                                None => Value::str(""),
                            })
                            .collect(),
                    })
                })
                .collect(),
        };
        evaluator.spend(
            found
                .iter()
                .map(|found| found.captures.len() + 1)
                .sum::<usize>(),
        )?;
        Ok(found)
    }
}

/// Characters before a byte offset.
fn characters(text: &str, offset: usize) -> i128 {
    text[..offset].chars().count() as i128
}

fn match_value(text: &str, found: &Found) -> Value {
    Value::dict(vec![
        (
            "start".into(),
            Value::Int(characters(text, found.range.start)),
        ),
        ("end".into(), Value::Int(characters(text, found.range.end))),
        ("text".into(), Value::str(&text[found.range.clone()])),
        ("captures".into(), Value::array(found.captures.clone())),
    ])
}

fn string_method(
    evaluator: &mut Evaluator,
    text: &Rc<str>,
    name: &str,
    arguments: &Arguments,
) -> Outcome<Value> {
    evaluator.spend(text.len() / 16)?;
    let count = || text.chars().count();
    let part = |range: std::ops::Range<usize>| -> String {
        text.chars()
            .skip(range.start)
            .take(range.end - range.start)
            .collect()
    };
    Ok(match name {
        "len" => Value::Int(count() as i128),
        "first" | "last" => {
            let character = if name == "first" {
                text.chars().next()
            } else {
                text.chars().next_back()
            };
            match character {
                Some(character) => Value::str(&character.to_string()),
                None => return fail("string is empty"),
            }
        }
        "at" => {
            let length = count();
            let found = position(integer(first(arguments)?)?, length)
                .filter(|index| *index < length)
                .map(|index| Value::str(&part(index..index + 1)));
            return or_default(found, arguments);
        }
        "slice" => Value::str(&part(bounds(arguments, count())?)),
        "clusters" | "codepoints" => {
            evaluator.spend(text.len())?;
            Value::array(clusters(text))
        }
        "rev" => Value::str(&text.chars().rev().collect::<String>()),
        "contains" => Value::Bool(contains(
            evaluator,
            &Value::Str(text.clone()),
            first(arguments)?,
        )?),
        "starts-with" | "ends-with" => {
            let found = match Needle::new(first(arguments)?)? {
                Needle::Text(needle) if name == "starts-with" => text.starts_with(&*needle),
                Needle::Text(needle) => text.ends_with(&*needle),
                needle => needle.all(evaluator, text)?.iter().any(|found| {
                    if name == "starts-with" {
                        found.range.start == 0
                    } else {
                        found.range.end == text.len()
                    }
                }),
            };
            Value::Bool(found)
        }
        "find" | "position" | "match" => {
            let found = Needle::new(first(arguments)?)?.all(evaluator, text)?;
            match (found.first(), name) {
                (None, _) => Value::None,
                (Some(found), "find") => Value::str(&text[found.range.clone()]),
                (Some(found), "position") => Value::Int(characters(text, found.range.start)),
                (Some(found), _) => match_value(text, found),
            }
        }
        "matches" => {
            let found = Needle::new(first(arguments)?)?.all(evaluator, text)?;
            evaluator.spend(found.len().saturating_mul(text.len()) / 16)?;
            Value::array(found.iter().map(|found| match_value(text, found)).collect())
        }
        "replace" => {
            let found = Needle::new(first(arguments)?)?.all(evaluator, text)?;
            let limit = match arguments.named("count") {
                Some(count) => usize::try_from(integer(count)?).unwrap_or(0),
                None => usize::MAX,
            };
            let replacement = nth(arguments, 1)?;
            let mut output = String::new();
            let mut end = 0;
            for found in found.iter().take(limit) {
                output.push_str(&text[end..found.range.start]);
                end = found.range.end;
                let piece = match replacement {
                    Value::Function(function) => {
                        evaluator.spend(text.len() / 16)?;
                        apply(evaluator, function, vec![match_value(text, found)])?.text()
                    }
                    value => value.text(),
                };
                let Some(piece) = piece else {
                    return fail("replacement must be a string");
                };
                evaluator.spend(piece.len() / 16)?;
                output.push_str(&piece);
            }
            output.push_str(&text[end..]);
            Value::str(&output)
        }
        "split" => {
            let parts: Vec<String> = match arguments.positional.first() {
                None | Some(Value::None) => text.split_whitespace().map(str::to_owned).collect(),
                Some(separator) => {
                    let mut parts = Vec::new();
                    let mut end = 0;
                    for found in Needle::new(separator)?.all(evaluator, text)? {
                        parts.push(text[end..found.range.start].to_owned());
                        end = found.range.end;
                    }
                    parts.push(text[end..].to_owned());
                    parts
                }
            };
            Value::array(parts.iter().map(|part| Value::str(part)).collect())
        }
        "trim" => {
            let side = arguments.named("at");
            let start = !matches!(side, Some(Value::Alignment(Some(Horizontal::End), _)));
            let end = !matches!(side, Some(Value::Alignment(Some(Horizontal::Start), _)));
            let repeat = !matches!(arguments.named("repeat"), Some(Value::Bool(false)));
            let pattern = match arguments.positional.first() {
                None | Some(Value::None) => {
                    let mut rest: &str = text;
                    if start {
                        rest = rest.trim_start();
                    }
                    if end {
                        rest = rest.trim_end();
                    }
                    return Ok(Value::str(rest));
                }
                Some(pattern) => Needle::new(pattern)?,
            };
            let found = pattern.all(evaluator, text)?;
            let (mut low, mut high) = (0, text.len());
            if start {
                for found in &found {
                    if found.range.start != low || found.range.is_empty() {
                        break;
                    }
                    low = found.range.end;
                    if !repeat {
                        break;
                    }
                }
            }
            if end {
                for found in found.iter().rev() {
                    if found.range.end != high || found.range.start < low {
                        break;
                    }
                    high = found.range.start;
                    if !repeat {
                        break;
                    }
                }
            }
            Value::str(&text[low..high])
        }
        name => return fail(format!("string has no method {name:?}")),
    })
}

fn content_method(
    content: &super::value::Content,
    name: &str,
    arguments: &Arguments,
) -> Outcome<Value> {
    let key = arguments.positional.first().and_then(Value::text);
    Ok(match name {
        "func" => match content.as_slice() {
            [Node::Element(element)] if super::elements::is_element(element.name) => {
                Value::Function(Function::Element(element.name))
            }
            [Node::Text(_)] => Value::Function(Function::Element("text")),
            _ => return fail("content is not a single element"),
        },
        "has" => {
            let Some(key) = key else {
                return fail("not a string");
            };
            Value::Bool(content.iter().any(|node| match node {
                Node::Text(_) => key == "body",
                Node::Element(element) => element.field(&key).is_some(),
                Node::Raw(_) | Node::Label(_) => false,
            }))
        }
        "at" => {
            let Some(key) = key else {
                return fail("not a string");
            };
            return or_default(content_field(content, &key), arguments);
        }
        _ => match content.as_slice() {
            [Node::Element(element)] => Value::dict(
                element
                    .fields()
                    .iter()
                    .map(|(name, value)| (name.clone(), value.clone()))
                    .collect(),
            ),
            [Node::Text(text)] => Value::dict(vec![(
                "body".into(),
                Value::content(vec![Node::Raw(text.clone())]),
            )]),
            [Node::Raw(_)] => Value::dict(Vec::new()),
            _ => return fail("content is not a single element"),
        },
    })
}

fn color_method(color: &Color, name: &str, arguments: &Arguments) -> Outcome<Value> {
    let change: Box<dyn Fn(f64) -> f64> = match name {
        "negate" => Box::new(|channel| 1.0 - channel),
        "lighten" => {
            let amount = super::functions::number(first(arguments)?)?;
            Box::new(move |channel| channel + (1.0 - channel) * amount)
        }
        _ => {
            let amount = super::functions::number(first(arguments)?)?;
            Box::new(move |channel| channel * (1.0 - amount))
        }
    };
    Ok(Value::Color(match color {
        Color::Rgb([red, green, blue, alpha]) => {
            Color::Rgb([change(*red), change(*green), change(*blue), *alpha])
        }
        Color::Cmyk(channels) => Color::Cmyk(channels.map(change)),
        Color::Luma(channel) => Color::Luma(change(*channel)),
    }))
}

fn counter_method(
    evaluator: &mut Evaluator,
    counter: &Rc<str>,
    name: &str,
    arguments: &Arguments,
) -> Outcome<Value> {
    let current = evaluator.counters.get(counter).copied().unwrap_or(0);
    let next = match name {
        "display" => return Ok(Value::str(&current.to_string())),
        "step" => current.saturating_add(1),
        _ => match first(arguments)? {
            Value::Function(function) => {
                integer(&apply(evaluator, function, vec![Value::Int(current)])?)?
            }
            value => integer(value)?,
        },
    };
    evaluator.counters.insert(counter.clone(), next);
    Ok(Value::None)
}

fn function_method(function: &Function, name: &str, arguments: Arguments) -> Outcome<Value> {
    if name == "with" {
        let parts = [
            Value::Function(function.clone()).extent(),
            arguments.extent(),
        ];
        let extent = enclosing(parts.into_iter());
        let combined = Rc::new((function.clone(), arguments));
        return Ok(Value::Function(Function::With(combined, extent)));
    }
    if matches!(name, "and" | "or") {
        // Combined selectors match nothing in the reference converter.
        return Ok(Value::Function(Function::Where(Rc::new(Selector::Label))));
    }
    let Function::Element(element) = function else {
        return fail("function is not an element function");
    };
    Ok(Value::Function(Function::Where(Rc::new(
        Selector::Element(element, arguments.named),
    ))))
}

/// Civil date of a day counted from 1970-01-01.
pub(super) fn civil_date(days: i64) -> (i64, u8, u8) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month as u8, day as u8)
}

/// Day of the week from 1 for Monday.
fn weekday((year, month, day): (i64, u8, u8)) -> i64 {
    const OFFSETS: [i64; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let year = if month < 3 { year - 1 } else { year };
    let sunday_based = (year + year.div_euclid(4) - year.div_euclid(100)
        + year.div_euclid(400)
        + OFFSETS[usize::from(month.clamp(1, 12)) - 1]
        + i64::from(day))
    .rem_euclid(7);
    if sunday_based == 0 { 7 } else { sunday_based }
}

fn datetime_method(value: &DateTime, name: &str, arguments: &Arguments) -> Outcome<Value> {
    let number = |value: Option<i64>| value.map_or(Value::None, |value| Value::Int(value.into()));
    let time = |select: fn((u8, u8, u8)) -> u8| value.time.map(|time| i64::from(select(time)));
    Ok(match name {
        "year" => number(value.date.map(|(year, _, _)| year)),
        "month" => number(value.date.map(|(_, month, _)| month.into())),
        "day" => number(value.date.map(|(_, _, day)| day.into())),
        "weekday" => number(value.date.map(weekday)),
        "hour" => number(time(|(hour, _, _)| hour)),
        "minute" => number(time(|(_, minute, _)| minute)),
        "second" => number(time(|(_, _, second)| second)),
        _ => match arguments.positional.first().and_then(Value::text) {
            Some(pattern) => Value::str(&format_datetime(value, &pattern)?),
            None => Value::str(&display_datetime(value)),
        },
    })
}

fn format_datetime(value: &DateTime, pattern: &str) -> Outcome<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const DAYS: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    let mut output = String::new();
    let mut rest = pattern;
    while let Some((before, after)) = rest.split_once('[') {
        output.push_str(before);
        let Some((component, tail)) = after.split_once(']') else {
            return fail("Could not parse display format");
        };
        rest = tail;
        let mut words = component.split_whitespace();
        let name = words.next().unwrap_or_default();
        let option = |key: &str| {
            component
                .split_whitespace()
                .filter_map(|word| word.split_once(':'))
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value)
        };
        let (year, month, day) = value.date.unwrap_or((0, 1, 1));
        let (hour, minute, second) = value.time.unwrap_or((0, 0, 0));
        let textual = matches!(option("repr"), Some("long" | "short"));
        let number = match name {
            "year" => {
                output.push_str(&year.to_string());
                continue;
            }
            "month" if textual => {
                output.push_str(MONTHS[usize::from(month.clamp(1, 12)) - 1]);
                continue;
            }
            "weekday" => {
                let index = (weekday((year, month, day)) - 1).clamp(0, 6) as usize;
                match option("repr") {
                    Some("long") => output.push_str(DAYS[index]),
                    Some("short") => output.push_str(&DAYS[index][..3]),
                    _ => {}
                }
                continue;
            }
            "period" => {
                output.push_str(if hour < 12 { "AM" } else { "PM" });
                continue;
            }
            "day" => day,
            "month" => {
                output.push_str(&format!("{month:02}"));
                continue;
            }
            "hour" => hour,
            "minute" => minute,
            "second" => second,
            _ => return fail(format!("Could not parse display format: {name:?}")),
        };
        output.push_str(&match option("padding") {
            Some("none") => number.to_string(),
            None if name == "day" => number.to_string(),
            Some("space") => format!("{number:2}"),
            _ => format!("{number:02}"),
        });
    }
    output.push_str(rest);
    Ok(output)
}
