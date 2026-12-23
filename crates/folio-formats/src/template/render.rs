//! Filling in a parsed template.

use super::TemplateError;
use super::parser::{Part, Pipe, Variable};
use super::value::TemplateValue;
use crate::layout::{self, Doc, Node};
use std::collections::BTreeMap;

/// Bounds the work of nested loops over long lists.
const MAX_STEPS: usize = 20_000_000;

pub(super) fn render(parts: &[Part], root: TemplateValue) -> Result<Doc, TemplateError> {
    let mut renderer = Renderer {
        root,
        loops: Vec::new(),
        column: 0,
        steps: 0,
    };
    renderer.parts(parts)
}

struct Renderer {
    root: TemplateValue,
    /// The variable and the current value of each open loop.
    loops: Vec<(Vec<String>, TemplateValue)>,
    column: usize,
    steps: usize,
}

impl Renderer {
    fn parts(&mut self, parts: &[Part]) -> Result<Doc, TemplateError> {
        let mut output = Doc::default();
        for part in parts {
            self.steps += 1;
            if self.steps > MAX_STEPS {
                return Err(TemplateError::new("template output is too large"));
            }
            output.push(self.part(part)?);
        }
        Ok(output)
    }

    fn part(&mut self, part: &Part) -> Result<Doc, TemplateError> {
        match part {
            Part::Literal(doc) => {
                self.column = column_after(doc.nodes(), self.column);
                Ok(doc.clone())
            }
            Part::Interpolate(variable) => {
                let mut doc = Doc::default();
                append_text(&self.resolve(variable), &mut doc);
                self.column = column_after(doc.nodes(), self.column);
                Ok(doc)
            }
            Part::If(condition, then, otherwise) => match self.resolve(condition).is_truthy() {
                true => self.parts(then),
                false => self.parts(otherwise),
            },
            Part::For(variable, body, separator) => {
                let values = match self.resolve(variable) {
                    TemplateValue::Null => Vec::new(),
                    TemplateValue::List(values) => values,
                    value => vec![value],
                };
                let mut output = Doc::default();
                for (index, value) in values.into_iter().enumerate() {
                    if index > 0 {
                        output.push(self.parts(separator)?);
                    }
                    self.loops.push((variable.path.clone(), value));
                    let body = self.parts(body);
                    self.loops.pop();
                    output.push(body?);
                }
                Ok(output)
            }
            Part::Nested(parts) => {
                let column = self.column;
                Ok(layout::nest(column, self.parts(parts)?))
            }
            Part::Partial(parts, pipes) => {
                let value = TemplateValue::Text(self.parts(parts)?);
                Ok(match pipes.iter().fold(value, apply) {
                    TemplateValue::Text(doc) => doc,
                    _ => Doc::default(),
                })
            }
        }
    }

    fn resolve(&self, variable: &Variable) -> TemplateValue {
        let path = &variable.path;
        let found = if path[0] == "it" {
            self.loops
                .last()
                .and_then(|(_, value)| value.lookup(&path[1..]))
        } else {
            match self
                .loops
                .iter()
                .rev()
                .find_map(|(name, value)| Some((value, path.strip_prefix(name.as_slice())?)))
            {
                Some((value, rest)) => value.lookup(rest),
                None => self.root.lookup(path),
            }
        };
        let value = found.cloned().unwrap_or(TemplateValue::Null);
        variable.pipes.iter().fold(value, apply)
    }
}

fn append_text(value: &TemplateValue, output: &mut Doc) {
    match value {
        TemplateValue::Null => {}
        TemplateValue::Bool(value) => output.push(value.to_string()),
        TemplateValue::Map(_) => output.push("true"),
        TemplateValue::List(values) => values.iter().for_each(|value| append_text(value, output)),
        TemplateValue::Text(doc) => {
            let mut doc = doc.clone();
            if matches!(doc.nodes().last(), Some(Node::NewLine | Node::Cr)) {
                doc.nodes_mut().pop();
            }
            output.push(doc);
        }
    }
}

fn column_after(nodes: &[Node], start: usize) -> usize {
    nodes.iter().fold(start, |column, node| match node {
        Node::Text(text) | Node::Fill(text) => column + layout::width(text),
        Node::Rect(size, _) => column + size,
        Node::Space => column + 1,
        Node::Cr | Node::NewLine | Node::Blank(_) => 0,
        Node::Prefixed(_, inner) | Node::Flush(inner) => column_after(inner.nodes(), column),
        Node::BeforeNonBlank(_) | Node::AfterBreak(_) => column,
    })
}

fn apply(value: TemplateValue, pipe: &Pipe) -> TemplateValue {
    use TemplateValue::{List, Map, Null, Text};
    match (pipe, value) {
        (Pipe::Length, Text(doc)) => doc.render(None).chars().count().to_string().into(),
        (Pipe::Length, List(values)) => values.len().to_string().into(),
        (Pipe::Length, Map(fields)) => fields.len().to_string().into(),
        (Pipe::Length, _) => "0".into(),
        (Pipe::Pairs, List(values)) => List(
            values
                .into_iter()
                .enumerate()
                .map(|(index, value)| pair((index + 1).to_string(), value))
                .collect(),
        ),
        (Pipe::Pairs, Map(fields)) => List(
            fields
                .into_iter()
                .map(|(name, value)| pair(name, value))
                .collect(),
        ),
        (Pipe::First, List(values)) => values.into_iter().next().unwrap_or(Null),
        (Pipe::Last, List(values)) => values.into_iter().next_back().unwrap_or(Null),
        (Pipe::Rest, List(values)) => List(values.into_iter().skip(1).collect()),
        (Pipe::AllButLast, List(mut values)) => {
            values.pop();
            List(values)
        }
        (Pipe::Reverse, List(mut values)) => {
            values.reverse();
            List(values)
        }
        (Pipe::Uppercase, value) => each_text(value, &|doc| map_text(doc, &str::to_uppercase)),
        (Pipe::Lowercase, value) => each_text(value, &|doc| map_text(doc, &str::to_lowercase)),
        (Pipe::Reverse, Text(doc)) => Text(map_text(doc, &|source| source.chars().rev().collect())),
        (Pipe::Chomp, value) => each_text(value, &Doc::chomp),
        (Pipe::Nowrap, value) => each_text(value, &Doc::nowrap),
        (Pipe::Alpha, value) => each_text(value, &|doc| numeral(doc, alphabetic)),
        (Pipe::Roman, value) => each_text(value, &|doc| numeral(doc, roman)),
        (Pipe::Block(justify, width, left, right), Text(doc)) => {
            let mut block = Doc::default();
            if !left.is_empty() {
                block.push(layout::fill(left));
            }
            block.push(layout::rect(*justify, *width, &doc));
            if !right.is_empty() {
                block.push(layout::fill(right));
            }
            Text(block)
        }
        (_, value) => value,
    }
}

fn pair(key: String, value: TemplateValue) -> TemplateValue {
    TemplateValue::Map(BTreeMap::from([
        ("key".to_owned(), key.into()),
        ("value".to_owned(), value),
    ]))
}

fn each_text(value: TemplateValue, edit: &dyn Fn(Doc) -> Doc) -> TemplateValue {
    match value {
        TemplateValue::Text(doc) => TemplateValue::Text(edit(doc)),
        TemplateValue::List(values) => TemplateValue::List(
            values
                .into_iter()
                .map(|value| each_text(value, edit))
                .collect(),
        ),
        TemplateValue::Map(fields) => TemplateValue::Map(
            fields
                .into_iter()
                .map(|(name, value)| (name, each_text(value, edit)))
                .collect(),
        ),
        value => value,
    }
}

fn map_text(mut doc: Doc, edit: &dyn Fn(&str) -> String) -> Doc {
    for node in doc.nodes_mut() {
        match node {
            Node::Text(text) => *text = edit(text),
            Node::Prefixed(_, inner) | Node::Flush(inner) | Node::BeforeNonBlank(inner) => {
                *inner = map_text(std::mem::take(inner), edit);
            }
            _ => {}
        }
    }
    doc
}

fn numeral(doc: Doc, format: fn(u32) -> Option<String>) -> Doc {
    match doc.render(None).parse().ok().and_then(format) {
        Some(numeral) => numeral.into(),
        None => doc,
    }
}

fn alphabetic(number: u32) -> Option<String> {
    let index = number.checked_sub(1)? % 26;
    char::from_u32(u32::from('a') + index).map(String::from)
}

fn roman(mut number: u32) -> Option<String> {
    const NUMERALS: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    if number >= 4000 {
        return None;
    }
    let mut numeral = String::new();
    for (value, digits) in NUMERALS {
        while number >= value {
            numeral.push_str(digits);
            number -= value;
        }
    }
    Some(numeral)
}
