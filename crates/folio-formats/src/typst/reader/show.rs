//! Show rules: selectors and their application to content.
use super::eval::{Evaluator, Failure};
use super::value::{
    Arguments, Content, Element, Extent, Function, Node, Pattern, Value, content, enclosing,
};
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub(crate) enum Selector {
    Element(&'static str, Vec<(Rc<str>, Value)>),
    Text(Rc<str>),
    Regex(Rc<Pattern>),
    /// Matches nothing: labels are not attached when rules apply.
    Label,
}

impl Selector {
    pub(super) fn from_value(value: &Value) -> Option<Self> {
        Some(match value {
            Value::Function(Function::Element(name)) => Self::Element(name, Vec::new()),
            Value::Function(Function::Where(selector)) => (**selector).clone(),
            Value::Str(text) => Self::Text(text.clone()),
            Value::Symbol(symbol) => Self::Text(symbol.text.clone()),
            Value::Regex(pattern) => Self::Regex(pattern.clone()),
            Value::Label(_) => Self::Label,
            _ => return None,
        })
    }

    pub(super) fn extent(&self) -> Extent {
        match self {
            Self::Element(_, fields) => enclosing(fields.iter().map(|(_, value)| value.extent())),
            _ => Extent::default(),
        }
    }

    fn matches(&self, element: &Element) -> bool {
        match self {
            Self::Element(name, fields) => {
                *name == element.name
                    && fields.iter().all(|(field, expected)| {
                        element
                            .field(field)
                            .is_some_and(|value| value.equals(expected))
                    })
            }
            _ => false,
        }
    }
}

#[derive(Debug)]
pub(super) enum Transform {
    Function(Function),
    Content(Content),
    /// A set rule, which only affects styling the document model drops.
    Style,
}

#[derive(Debug)]
pub(super) struct ShowRule {
    pub(super) selector: Selector,
    pub(super) transform: Transform,
    /// A rule does not apply to what it produces.
    pub(super) active: Cell<bool>,
}

impl Evaluator {
    /// Apply every rule in scope, the latest first.
    pub(super) fn apply_show_rules(&mut self, mut target: Content) -> Result<Content, Failure> {
        for index in (0..self.show_rules.len()).rev() {
            let Some(rule) = self.show_rules.get(index).cloned() else {
                continue;
            };
            if !rule.active.get() {
                continue;
            }
            self.spend(target.len() + rule.selector.extent().weight())?;
            let applies = target.iter().any(|node| match (node, &rule.selector) {
                (Node::Text(_), Selector::Text(_) | Selector::Regex(_)) => true,
                (Node::Element(element), selector) => selector.matches(element),
                _ => false,
            });
            if !applies {
                continue;
            }
            let mut output = Vec::with_capacity(target.len());
            for node in target.iter() {
                match (node, &rule.selector) {
                    (Node::Text(text), Selector::Text(_) | Selector::Regex(_)) => {
                        self.replace_text(&rule, text, &mut output)?;
                    }
                    (Node::Element(element), selector) if selector.matches(element) => {
                        let shown = self.replacement(&rule, node.clone())?;
                        self.spend(shown.len())?;
                        output.extend(shown.iter().cloned());
                    }
                    _ => output.push(node.clone()),
                }
            }
            target = content(output);
        }
        Ok(target)
    }

    fn replacement(&mut self, rule: &ShowRule, node: Node) -> Result<Content, Failure> {
        match &rule.transform {
            Transform::Content(replacement) => Ok(replacement.clone()),
            Transform::Style => Ok(content(vec![node])),
            Transform::Function(function) => {
                rule.active.set(false);
                let arguments = Arguments {
                    positional: vec![Value::content(vec![node])],
                    named: Vec::new(),
                };
                let shown = self.call(function, arguments);
                rule.active.set(true);
                Ok(shown?.display())
            }
        }
    }

    fn replace_text(
        &mut self,
        rule: &ShowRule,
        text: &Rc<str>,
        output: &mut Vec<Node>,
    ) -> Result<(), Failure> {
        let ranges: Vec<_> = match &rule.selector {
            Selector::Text(needle) if !needle.is_empty() => text
                .match_indices(&**needle)
                .map(|(start, found)| start..start + found.len())
                .collect(),
            Selector::Regex(pattern) => pattern
                .regex
                .find_iter(&**text)
                .map(|found| found.range())
                .filter(|range| !range.is_empty())
                .collect(),
            _ => Vec::new(),
        };
        self.spend(text.len() / 16)?;
        let mut position = 0;
        for range in ranges {
            if position < range.start {
                output.push(Node::Text(text[position..range.start].into()));
            }
            position = range.end;
            let shown = self.replacement(rule, Node::Text(text[range].into()))?;
            self.spend(shown.len() + 1)?;
            output.extend(shown.iter().cloned());
        }
        if position < text.len() {
            output.push(if position == 0 {
                Node::Text(text.clone())
            } else {
                Node::Text(text[position..].into())
            });
        }
        Ok(())
    }
}
