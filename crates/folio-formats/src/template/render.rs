//! Filling in a parsed template.

use super::TemplateError;
use super::parser::{Part, Pipe, Variable};
use super::value::TemplateValue;
use crate::layout::{self, Doc, Node};
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::BTreeMap;

/// Bounds the work of nested loops over long lists.
const MAX_STEPS: usize = 2_000_000;

/// What any template may produce, as counted by [`Size`].
const BASE_BUDGET: usize = 128 * 1024 * 1024;

/// How often a template may produce the size of all its variables together. A
/// large document appears in its variables once, as the body.
const VARIABLE_COPIES: usize = 8;

/// The memory of one layout node or value without its text.
const NODE_WEIGHT: usize = 64;

pub(super) fn render(parts: &[Part], root: TemplateValue) -> Result<Doc, TemplateError> {
    let mut variables = Size::default();
    variables.add_value(&root);
    let copies = variables.weight.saturating_mul(VARIABLE_COPIES);
    render_within(parts, root, BASE_BUDGET.saturating_add(copies))
}

fn render_within(parts: &[Part], root: TemplateValue, budget: usize) -> Result<Doc, TemplateError> {
    let mut uses = BTreeMap::new();
    count_uses(parts, 1, &mut uses);
    let mut renderer = Renderer {
        root,
        uses,
        loops: Vec::new(),
        column: 0,
        steps: 0,
        budget: Cell::new(budget),
        blocks: Cell::new(0),
        rows: Cell::new(0),
    };
    renderer.parts(parts)
}

/// How large a piece of the output is.
#[derive(Default)]
struct Size {
    /// Bytes of text, prefixes and padding, and the nodes that hold them.
    weight: usize,
    /// Places where a line can end.
    breaks: usize,
    /// The height of the tallest rectangle.
    rows: usize,
}

impl Size {
    fn of(nodes: &[Node]) -> Self {
        let mut size = Self::default();
        size.add_nodes(nodes);
        size
    }

    fn add(&mut self, weight: usize, breaks: usize) {
        self.weight = self
            .weight
            .saturating_add(NODE_WEIGHT)
            .saturating_add(weight);
        self.breaks = self.breaks.saturating_add(breaks);
    }

    fn add_nodes(&mut self, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Text(text)
                | Node::Sized(_, text)
                | Node::Fill(text)
                | Node::AfterBreak(text) => {
                    self.add(text.len(), 0);
                }
                Node::Lines(text) => {
                    self.add(
                        text.len(),
                        text.bytes().filter(|byte| *byte == b'\n').count(),
                    );
                }
                Node::Rect(columns, lines) => {
                    let text = lines.iter().map(String::len).sum::<usize>();
                    let padding = columns
                        .saturating_add(NODE_WEIGHT)
                        .saturating_mul(lines.len());
                    self.add(text.saturating_add(padding), lines.len());
                    self.rows = self.rows.max(lines.len());
                }
                Node::Prefixed(prefix, inner) => {
                    let inner = Self::of(inner.nodes());
                    let prefixes = inner.breaks.saturating_add(1).saturating_mul(prefix.len());
                    self.add(inner.weight.saturating_add(prefixes), inner.breaks);
                    self.rows = self.rows.max(inner.rows);
                }
                Node::BeforeNonBlank(inner) | Node::Flush(inner) => {
                    self.add(0, 0);
                    self.add_nodes(inner.nodes());
                }
                Node::Style(_) => self.add(0, 0),
                Node::Space | Node::Cr | Node::NewLine => self.add(0, 1),
                Node::Blank(count) => self.add(*count, *count),
            }
        }
    }

    fn add_value(&mut self, value: &TemplateValue) {
        self.add(0, 0);
        match value {
            TemplateValue::Null | TemplateValue::Bool(_) => {}
            TemplateValue::Text(doc) => self.add_nodes(doc.nodes()),
            TemplateValue::List(values) => values.iter().for_each(|value| self.add_value(value)),
            TemplateValue::Map(fields) => {
                for (name, value) in fields {
                    self.add(name.len(), 0);
                    self.add_value(value);
                }
            }
        }
    }
}

/// How often a template reads each variable, by the first part of its name.
fn count_uses<'a>(parts: &'a [Part], times: usize, uses: &mut BTreeMap<&'a str, usize>) {
    for part in parts {
        let variable = match part {
            Part::Interpolate(variable) | Part::If(variable, ..) | Part::For(variable, ..) => {
                variable
            }
            Part::Literal(_) => continue,
            Part::Nested(parts) | Part::Partial(parts, _) => {
                count_uses(parts, times, uses);
                continue;
            }
        };
        if let Some(name) = variable.path.first() {
            *uses.entry(name).or_default() += times;
        }
        // Something in a loop can be read any number of times.
        let (first, second, times) = match part {
            Part::If(_, then, otherwise) => (then, otherwise, times),
            Part::For(_, body, separator) => (body, separator, 2),
            _ => continue,
        };
        count_uses(first, times, uses);
        count_uses(second, times, uses);
    }
}

struct Renderer<'a> {
    root: TemplateValue,
    uses: BTreeMap<&'a str, usize>,
    /// The variable and the current value of each open loop.
    loops: Vec<(Vec<String>, TemplateValue)>,
    column: usize,
    steps: usize,
    /// How much more may be produced.
    budget: Cell<usize>,
    /// The width of all blocks made by pipes. Each can be padded to the height
    /// of the tallest rectangle, if that stands beside it.
    blocks: Cell<usize>,
    /// The height of the tallest rectangle so far.
    rows: Cell<usize>,
}

impl Renderer<'_> {
    fn parts(&mut self, parts: &[Part]) -> Result<Doc, TemplateError> {
        let mut output = Doc::default();
        for part in parts {
            self.steps += 1;
            if self.steps > MAX_STEPS {
                return Err(too_large());
            }
            output.push(self.part(part)?);
        }
        Ok(output)
    }

    fn part(&mut self, part: &Part) -> Result<Doc, TemplateError> {
        match part {
            Part::Literal(doc) => {
                self.charge(Size::of(doc.nodes()).weight)?;
                self.column = column_after(doc.nodes(), self.column);
                Ok(doc.clone())
            }
            Part::Interpolate(variable) => {
                let value = match self.take_last_use(variable) {
                    Some(value) => Cow::Owned(value),
                    None => self.resolve(variable)?,
                };
                let mut size = Size::default();
                // A map is printed as a word, whatever it holds.
                if !matches!(*value, TemplateValue::Map(_)) {
                    size.add_value(&value);
                }
                self.charge(size.weight)?;
                self.place_rows(size.rows, self.column)?;
                let mut doc = Doc::default();
                append_text(value.into_owned(), &mut doc);
                self.column = column_after(doc.nodes(), self.column);
                Ok(doc)
            }
            Part::If(condition, then, otherwise) => {
                let value = self.resolve(condition)?;
                let holds = value.is_truthy();
                if !holds {
                    // Every value of a list was looked at.
                    let mut size = Size::default();
                    size.add_value(&value);
                    self.charge(size.weight)?;
                }
                self.parts(if holds { then } else { otherwise })
            }
            Part::For(variable, body, separator) => {
                let value = self.resolve(variable)?;
                let mut size = Size::default();
                size.add_value(&value);
                self.charge(size.weight)?;
                let values = match value.into_owned() {
                    TemplateValue::Null => Vec::new(),
                    TemplateValue::List(values) => values,
                    value => vec![value],
                };
                let mut items = Vec::with_capacity(values.len());
                for value in values {
                    self.loops.push((variable.path.clone(), value));
                    let body = self.parts(body);
                    self.loops.pop();
                    items.push(body?);
                }
                // The separator counts once for the column after the loop,
                // whatever the number of items.
                let separator = self.parts(separator)?;
                let copies = items.len().saturating_sub(1);
                let weight = Size::of(separator.nodes()).weight;
                self.charge(weight.saturating_mul(copies))?;
                let mut output = Doc::default();
                for (index, item) in items.into_iter().enumerate() {
                    if index > 0 {
                        output.push(separator.clone());
                    }
                    output.push(item);
                }
                Ok(output)
            }
            Part::Nested(parts) => {
                let column = self.column;
                let content = self.parts(parts)?;
                if column > 0 {
                    let breaks = Size::of(content.nodes()).breaks;
                    self.charge(breaks.saturating_add(1).saturating_mul(column))?;
                }
                Ok(layout::nest(column, content))
            }
            Part::Partial(parts, pipes) => {
                let column = self.column;
                let content = self.parts(parts)?;
                if pipes.is_empty() {
                    return Ok(content);
                }
                let TemplateValue::Text(content) = self.pipe(content.into(), pipes)? else {
                    return Ok(Doc::default());
                };
                self.place_rows(Size::of(content.nodes()).rows, column)?;
                Ok(content)
            }
        }
    }

    fn charge(&self, amount: usize) -> Result<(), TemplateError> {
        let rest = self.budget.get().checked_sub(amount);
        self.budget.set(rest.ok_or_else(too_large)?);
        Ok(())
    }

    /// Allow for a rectangle of this height that starts at `column`.
    fn place_rows(&self, rows: usize, column: usize) -> Result<(), TemplateError> {
        self.charge(rows.saturating_mul(column))?;
        let more = rows.saturating_sub(self.rows.get());
        self.charge(more.saturating_mul(self.blocks.get()))?;
        self.rows.set(self.rows.get() + more);
        Ok(())
    }

    /// The value of a variable that nothing else in the template reads, such as
    /// the body in most of them. It need not be copied.
    fn take_last_use(&mut self, variable: &Variable) -> Option<TemplateValue> {
        let [name] = variable.path.as_slice() else {
            return None;
        };
        let is_last = variable.pipes.is_empty()
            && self.loops.is_empty()
            && self.uses.get(name.as_str()) == Some(&1);
        match &mut self.root {
            TemplateValue::Map(fields) if is_last => fields.remove(name),
            _ => None,
        }
    }

    fn resolve(&self, variable: &Variable) -> Result<Cow<'_, TemplateValue>, TemplateError> {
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
        let Some(value) = found else {
            return self
                .pipe(TemplateValue::Null, &variable.pipes)
                .map(Cow::Owned);
        };
        if variable.pipes.is_empty() {
            return Ok(Cow::Borrowed(value));
        }
        let mut size = Size::default();
        size.add_value(value);
        self.charge(size.weight)?;
        self.pipe(value.clone(), &variable.pipes).map(Cow::Owned)
    }

    fn pipe(&self, value: TemplateValue, pipes: &[Pipe]) -> Result<TemplateValue, TemplateError> {
        pipes.iter().try_fold(value, |value, pipe| {
            let mut size = Size::default();
            size.add_value(&value);
            self.charge(size.weight)?;
            if let Pipe::Block(_, columns, left, right) = pipe {
                // Two rows of wrapped text fill one, unless a break ends them.
                let own = size.breaks.saturating_add(1).max(self.rows.get());
                let width = columns
                    .saturating_add(left.len())
                    .saturating_add(right.len());
                self.charge(own.saturating_mul(width))?;
                self.charge(size.weight)?;
                self.blocks.set(self.blocks.get().saturating_add(width));
            }
            Ok(apply(value, pipe))
        })
    }
}

fn too_large() -> TemplateError {
    TemplateError::new("template output is too large")
}

fn append_text(value: TemplateValue, output: &mut Doc) {
    match value {
        TemplateValue::Null => {}
        TemplateValue::Bool(value) => output.push(value.to_string()),
        TemplateValue::Map(_) => output.push("true"),
        TemplateValue::List(values) => values
            .into_iter()
            .for_each(|value| append_text(value, output)),
        TemplateValue::Text(mut doc) => {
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
        Node::Lines(text) => match text.rsplit_once('\n') {
            Some((_, last)) => layout::width(last),
            None => column + layout::width(text),
        },
        Node::Rect(size, _) | Node::Sized(size, _) => column + size,
        Node::Space => column + 1,
        Node::Cr | Node::NewLine | Node::Blank(_) => 0,
        Node::Prefixed(_, inner) | Node::Flush(inner) => column_after(inner.nodes(), column),
        Node::BeforeNonBlank(_) | Node::AfterBreak(_) | Node::Style(_) => column,
    })
}

fn apply(value: TemplateValue, pipe: &Pipe) -> TemplateValue {
    use TemplateValue::{List, Map, Null, Text};
    // A block of nothing still has its width and its borders.
    let value = match (pipe, value) {
        (Pipe::Block(..), Null) => Text(Doc::default()),
        (_, value) => value,
    };
    match (pipe, value) {
        (Pipe::Length, Text(doc)) => doc.plain_text().chars().count().to_string().into(),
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
        // The lines change places too, so the text is laid out first.
        (Pipe::Reverse, Text(doc)) => {
            let reversed: String = doc.plain_text().chars().rev().collect();
            Text(layout::text(&reversed))
        }
        (Pipe::Chomp, value) => each_text(value, &Doc::chomp),
        (Pipe::Nowrap, value) => each_text(value, &Doc::nowrap_nested),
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
            Node::Text(text) | Node::Lines(text) | Node::Sized(_, text) => *text = edit(text),
            Node::Rect(_, lines) => lines.iter_mut().for_each(|line| *line = edit(line)),
            Node::Prefixed(_, inner) | Node::Flush(inner) | Node::BeforeNonBlank(inner) => {
                *inner = map_text(std::mem::take(inner), edit);
            }
            _ => {}
        }
    }
    doc
}

fn numeral(doc: Doc, format: fn(u32) -> Option<String>) -> Doc {
    match doc.plain_text().parse().ok().and_then(format) {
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

#[cfg(test)]
mod tests {
    use super::super::parser::parse;
    use super::super::{TemplateContext, TemplateError};
    use super::{TemplateValue, render, render_within};
    use crate::layout::{Doc, text};

    fn variables(entries: Vec<(&str, TemplateValue)>) -> TemplateValue {
        let mut context = TemplateContext::new();
        for (name, value) in entries {
            context.insert(name, value);
        }
        context.into_value()
    }

    fn fill(source: &str, root: TemplateValue) -> Result<Doc, TemplateError> {
        let partial = |_: &str| Ok("$x$$x$".to_owned());
        render(&parse(source, &partial)?, root)
    }

    #[test]
    fn output_that_outgrows_the_variables_is_an_error() {
        let long = || TemplateValue::from("w".repeat(200_000));
        let lines = || TemplateValue::from("w\n".repeat(20_000));
        let many = || TemplateValue::from(vec!["q"; 5_000]);
        let bombs = [
            ("$x$".repeat(20_000), long()),
            ("$p.t()$".repeat(10_000), long()),
            ("$for(l)$$x$$endfor$".to_owned(), long()),
            ("$for(l)$$for(m)$$endfor$$endfor$".to_owned(), long()),
            ("$x/uppercase$".repeat(20_000), long()),
            ("$x$$^$$y$".to_owned(), long()),
            ("$y/left 10000$".to_owned(), long()),
            (
                format!("{}$y/left 1$", "$l/first/left 9000$".repeat(1_000)),
                long(),
            ),
            (
                format!("$y/left 1${}", "$l/first/left 9000$".repeat(1_000)),
                long(),
            ),
        ];
        for (source, x) in bombs {
            let root = variables(vec![("x", x), ("y", lines()), ("l", many()), ("m", many())]);
            let error = fill(&source, root).expect_err(&source[..source.len().min(60)]);
            assert_eq!(error.message, "template output is too large");
        }
    }

    #[test]
    fn a_large_body_can_be_repeated() {
        let body = "<p>word</p>\n".repeat(200_000);
        let source = "$if(body)$$body$$endif$\n  $body$\n$body/nowrap$";
        let root = variables(vec![("body", body.as_str().into())]);
        let parts = parse(source, &|_| unreachable!()).unwrap();
        // The fixed part of the budget is not what makes room for it.
        let mut size = super::Size::default();
        size.add_value(&root);
        let output = render_within(&parts, root, size.weight * super::VARIABLE_COPIES).unwrap();
        assert!(output.render(None).len() > 3 * body.len());
        let root = variables(vec![("body", text(&body).into())]);
        assert!(render_within(&parts, root, size.weight).is_err());
    }
}
