//! Bounded evaluation of Typst markup and code. Nothing here can reach files,
//! the network or the clock; work, nesting and output size are all limited.
use super::elements;
use super::functions;
use super::show::{Selector, ShowRule, Transform};
use super::value::{
    Arguments, Array, Closure, Content, Element, Function, Length, Module, Node, Unit, Value,
    array, content, dict, enclosing,
};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use typst_syntax::ast::{self, AstNode, Expr};
use typst_syntax::{SyntaxKind, SyntaxNode};

/// Total work an evaluation may do, in roughly one unit per value touched.
const WORK_LIMIT: u64 = 20_000_000;
/// Nesting of evaluations, through syntax or through function calls.
const MAX_EVALUATION_DEPTH: u32 = 1536;
/// Inlines in the document, with 64 bytes of text counted as one more.
const MAX_OUTPUT: usize = 4_000_000;

#[derive(Debug)]
pub(super) struct Failure {
    pub(super) message: String,
    /// The failure is the refusal to open a file.
    pub(super) file_access_denied: bool,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            file_access_denied: false,
        }
    }
}

pub(super) type Outcome<T> = Result<T, Failure>;

pub(super) fn fail<T>(message: impl Into<String>) -> Outcome<T> {
    Err(Failure::from(message.into()))
}

pub(super) fn deny_file<T>(message: String) -> Outcome<T> {
    Err(Failure {
        message,
        file_access_denied: true,
    })
}

/// Only module sources interpret an initial `@` as a package specifier.
fn deny_module_source<T>(source: &Value, message: String) -> Outcome<T> {
    match source {
        Value::Str(path) if !path.starts_with('@') => deny_file(message),
        _ => fail(message),
    }
}

#[derive(Debug)]
enum Flow {
    Break,
    Continue,
    Return(Option<Value>),
}

type Scope = BTreeMap<Rc<str>, Value>;

pub(crate) struct Evaluator {
    scopes: Vec<Scope>,
    /// Arguments of the set rules in scope, by element.
    pub(super) styles: Rc<BTreeMap<&'static str, Arguments>>,
    pub(super) show_rules: Vec<Rc<ShowRule>>,
    pub(super) counters: BTreeMap<Rc<str>, i128>,
    /// Names resolve to symbols and math functions first.
    pub(super) math: bool,
    flow: Option<Flow>,
    /// Calls of user-defined functions in progress.
    calls: u32,
    work: u64,
    output: usize,
    depth: u32,
}

/// State a block restores when it ends.
struct Frame {
    styles: Rc<BTreeMap<&'static str, Arguments>>,
    show_rules: Vec<Rc<ShowRule>>,
}

impl Evaluator {
    pub(super) fn new() -> Self {
        Self {
            scopes: vec![Scope::new()],
            styles: Rc::default(),
            show_rules: Vec::new(),
            counters: BTreeMap::new(),
            math: false,
            flow: None,
            calls: 0,
            work: 0,
            output: 0,
            depth: 0,
        }
    }

    pub(super) fn spend(&mut self, amount: usize) -> Outcome<()> {
        self.work = self.work.saturating_add(amount as u64);
        if self.work > WORK_LIMIT {
            return fail("evaluation exceeds the reader's work limit");
        }
        Ok(())
    }

    /// Account for inlines and text added to the document. Content can be
    /// repeated by reference, so little source may ask for a lot of output.
    pub(super) fn produce(&mut self, inlines: usize, bytes: usize) -> Outcome<()> {
        self.spend(inlines + bytes / 16)?;
        self.output = self.output.saturating_add(inlines + bytes / 64);
        if self.output > MAX_OUTPUT {
            return fail("the document exceeds the reader's output limit");
        }
        Ok(())
    }

    pub(super) fn deeper<T>(&mut self, run: impl FnOnce(&mut Self) -> Outcome<T>) -> Outcome<T> {
        self.spend(1)?;
        if self.depth >= MAX_EVALUATION_DEPTH {
            return fail("evaluation exceeds the reader's nesting limit");
        }
        self.depth += 1;
        let result = run(self);
        self.depth -= 1;
        result
    }

    fn enter(&mut self) -> Frame {
        self.scopes.push(Scope::new());
        Frame {
            styles: self.styles.clone(),
            show_rules: self.show_rules.clone(),
        }
    }

    fn leave(&mut self, frame: Frame) {
        self.scopes.pop();
        self.styles = frame.styles;
        self.show_rules = frame.show_rules;
    }

    pub(super) fn define(&mut self, name: &str, value: Value) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.into(), value);
        }
    }

    pub(super) fn local(&self, name: &str) -> Option<Value> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .cloned()
    }

    fn variable(&mut self, name: &str) -> Outcome<Value> {
        if self.math {
            return self.math_variable(name);
        }
        self.local(name)
            .or_else(|| functions::member(Module::Std, name))
            .map_or_else(|| fail(format!("Identifier {name:?} not found")), Ok)
    }

    // Markup

    pub(super) fn document(&mut self, markup: ast::Markup<'_>) -> Outcome<Content> {
        let nodes: Vec<_> = markup.to_untyped().children().collect();
        self.markup(&nodes)
    }

    /// Evaluate a content block. Its show rules end with it, but as in the
    /// reference converter its variables and set rules do not.
    pub(super) fn block_markup(&mut self, markup: ast::Markup<'_>) -> Outcome<Content> {
        self.deeper(|this| {
            let show_rules = this.show_rules.clone();
            let nodes: Vec<_> = markup.to_untyped().children().collect();
            let result = this.markup(&nodes);
            this.show_rules = show_rules;
            result
        })
    }

    /// Contents of a bracketed block, where a line ending before the closing
    /// bracket also ends the paragraph.
    fn content_block(&mut self, block: ast::ContentBlock<'_>) -> Outcome<Content> {
        let body = self.block_markup(block.body())?;
        let last = block.body().to_untyped().children().next_back();
        let previous = block.body().to_untyped().children().rev().nth(1);
        let ends = last
            .is_some_and(|node| node.kind() == SyntaxKind::Space && node.text().contains('\n'))
            && previous.is_some_and(|node| node.kind() != SyntaxKind::Linebreak);
        let Some(Node::Text(text)) = body.last().filter(|_| ends) else {
            return Ok(body);
        };
        let mut nodes = body.to_vec();
        nodes.pop();
        let kept = text.trim_end_matches(char::is_whitespace);
        if !kept.is_empty() {
            nodes.push(Node::Text(kept.into()));
        }
        nodes.extend(elements::single("parbreak").display().iter().cloned());
        Ok(content(nodes))
    }

    fn markup(&mut self, nodes: &[&SyntaxNode]) -> Outcome<Content> {
        let mut writer = MarkupWriter::default();
        let mut index = 0;
        while let Some(node) = nodes.get(index) {
            self.spend(1)?;
            index += 1;
            if node.kind() == SyntaxKind::Space {
                let newline = node.text().contains('\n');
                writer.text.push(if newline { '\n' } else { ' ' });
                writer.previous_text = false;
                continue;
            }
            let Some(expression) = node.cast::<Expr<'_>>() else {
                continue;
            };
            match expression {
                Expr::Text(text) => {
                    writer.previous_text = true;
                    let shown = text.get().chars();
                    writer.text.extend(shown.map(|character| match character {
                        character if character.is_whitespace() => ' ',
                        character => character,
                    }));
                    continue;
                }
                Expr::Escape(escape) => {
                    writer.previous_text = true;
                    writer.text.push(escape.get());
                    continue;
                }
                Expr::Shorthand(shorthand) => {
                    let source = shorthand.to_untyped().text();
                    writer
                        .text
                        .push(if source == "-" { '-' } else { shorthand.get() });
                }
                Expr::SmartQuote(quote) => {
                    let opening = opens_quote(&writer, quote.double(), nodes.get(index).copied());
                    writer.text.push(match (quote.double(), opening) {
                        (true, true) => '“',
                        (true, false) => '”',
                        (false, true) => '‘',
                        (false, false) => '’',
                    });
                }
                Expr::Parbreak(_) => {
                    writer.flush(self)?;
                    writer.show(self, elements::single("parbreak"))?;
                }
                Expr::Linebreak(_) => {
                    writer.flush(self)?;
                    writer.show(self, elements::single("linebreak"))?;
                    if nodes.get(index).is_some_and(|node| is_gap(node)) {
                        index += 1;
                    }
                }
                Expr::Link(link) => {
                    writer.flush(self)?;
                    let mut url = link.get().to_string();
                    // Trailing punctuation belongs to the address here.
                    if let Some(next) = nodes.get(index)
                        && next.kind() == SyntaxKind::Text
                    {
                        let text = next.text();
                        let end = text
                            .find(|character| !".,;:!?".contains(character))
                            .unwrap_or(text.len());
                        url.push_str(&text[..end]);
                        writer.show(self, link_element(&url))?;
                        writer.text.push_str(&text[end..]);
                        writer.previous_text = end < text.len();
                        index += 1;
                        continue;
                    }
                    writer.show(self, link_element(&url))?;
                }
                Expr::Label(label) => {
                    writer.flush(self)?;
                    writer.nodes.push(Node::Label(label.get().into()));
                    index = skip_blank(nodes, index);
                }
                Expr::Ref(reference) => {
                    writer.flush(self)?;
                    let mut fields = BTreeMap::from([
                        ("target".into(), Value::Label(reference.target().into())),
                        ("supplement".into(), Value::Auto),
                    ]);
                    if let Some(supplement) = reference.supplement() {
                        let supplement = self.block_markup(supplement.body())?;
                        fields.insert("supplement".into(), Value::Content(supplement));
                        index = skip_blank(nodes, index);
                    }
                    writer.show(self, Value::element("ref", fields))?;
                }
                Expr::Strong(strong) => {
                    writer.flush(self)?;
                    let body = self.block_markup(strong.body())?;
                    writer.element(self, "strong", "body", Value::Content(body))?;
                }
                Expr::Emph(emph) => {
                    writer.flush(self)?;
                    let body = self.block_markup(emph.body())?;
                    writer.element(self, "emph", "body", Value::Content(body))?;
                }
                Expr::Raw(raw) => {
                    writer.flush(self)?;
                    let value = self.raw(raw);
                    writer.show(self, value)?;
                }
                Expr::Equation(equation) => {
                    writer.flush(self)?;
                    let value = self.equation(equation)?;
                    writer.show(self, value)?;
                }
                Expr::Heading(_) | Expr::List(_) | Expr::Enum(_) | Expr::Term(_)
                    if index > 2
                        && nodes[index - 2].kind() == SyntaxKind::Space
                        && nodes[index - 3].kind() == SyntaxKind::Linebreak =>
                {
                    // The line ending after a hard break is part of the break,
                    // so what follows does not start a block.
                    self.inline_block(node, &mut writer)?;
                }
                Expr::Heading(heading) => {
                    writer.flush(self)?;
                    let body = self.block_markup(heading.body())?;
                    let is_empty = body.is_empty();
                    let arguments = Arguments {
                        positional: vec![Value::Content(body)],
                        named: vec![("level".into(), Value::Int(heading.depth().get() as i128))],
                    };
                    let value = self.create("heading", arguments);
                    writer.show(self, value)?;
                    if is_empty {
                        // Keep a label after the marker apart.
                        writer.text.push(' ');
                    }
                    index = skip_lines(nodes, index);
                }
                Expr::List(_) | Expr::Enum(_) | Expr::Term(_) => {
                    writer.flush(self)?;
                    let end = index - 1 + list_length(&nodes[index - 1..]);
                    let value = self.list(&nodes[index - 1..end])?;
                    writer.show(self, value)?;
                    index = skip_lines(nodes, end);
                }
                Expr::Show(rule) if rule.selector().is_none() => {
                    writer.flush(self)?;
                    let transform = self.transform(rule.transform())?;
                    let rest = self.deeper(|this| this.markup(&nodes[index..]))?;
                    let shown = match transform {
                        Transform::Style => content(Vec::new()),
                        Transform::Content(replacement) => replacement,
                        Transform::Function(function) => {
                            let arguments = Arguments {
                                positional: vec![Value::Content(rest)],
                                named: Vec::new(),
                            };
                            self.call(&function, arguments)?.display()
                        }
                    };
                    writer.append(self, &shown)?;
                    return Ok(content(writer.nodes));
                }
                other => {
                    writer.flush(self)?;
                    let mut value = self.expression(other)?;
                    if self.calls == 0
                        && let Some(Flow::Return(returned)) =
                            self.flow.take_if(|flow| matches!(flow, Flow::Return(_)))
                    {
                        value = returned.unwrap_or(value);
                    }
                    if !matches!(value, Value::Content(_) | Value::Label(_) | Value::None) {
                        writer.text = value
                            .display()
                            .iter()
                            .map(|node| match node {
                                Node::Text(text) => text.as_ref(),
                                _ => "",
                            })
                            .collect();
                        writer.flush(self)?;
                    } else {
                        writer.show(self, value)?;
                    }
                    if self.flow.is_some() {
                        break;
                    }
                }
            }
            writer.previous_text = false;
        }
        writer.flush(self)?;
        Ok(content(writer.nodes))
    }

    /// Show the marker of a list item or heading as text, then its contents.
    fn inline_block(&mut self, node: &SyntaxNode, writer: &mut MarkupWriter) -> Outcome<()> {
        for child in node.children() {
            if child.kind() == SyntaxKind::Markup {
                writer.flush(self)?;
                let children: Vec<_> = child.children().collect();
                let shown = self.deeper(|this| this.markup(&children))?;
                writer.append(self, &shown)?;
            } else {
                writer.text.push_str(child.text());
            }
        }
        Ok(())
    }

    fn raw(&self, raw: ast::Raw<'_>) -> Value {
        let node = raw.to_untyped();
        let fence = node.children().next().map_or(0, |child| child.text().len());
        let source = source_text(node);
        let inner = source.get(fence..source.len().saturating_sub(fence));
        let mut language = raw.lang().map(|lang| Value::str(lang.get()));
        let mut text = raw
            .lines()
            .map(|line| line.get().as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if let Some(inner) = inner
            && fence >= 3
            && !inner.contains('\n')
        {
            let end = inner
                .find(|character: char| !character.is_alphanumeric() && !"-_".contains(character))
                .unwrap_or(inner.len());
            let (name, rest) = inner.split_at(end);
            language = (!name.is_empty()).then(|| Value::str(name));
            text = rest.strip_prefix(' ').unwrap_or(rest).to_owned();
        } else if fence == 1
            && let Some(inner) = inner
        {
            text = inner.to_owned();
        }
        Value::element(
            "raw",
            BTreeMap::from([
                ("block".into(), Value::Bool(fence >= 3)),
                ("lang".into(), language.unwrap_or(Value::None)),
                ("text".into(), Value::str(&text)),
            ]),
        )
    }

    fn list(&mut self, nodes: &[&SyntaxNode]) -> Outcome<Value> {
        let mut children = Vec::new();
        let mut named = Vec::new();
        let mut name = "list";
        for node in nodes {
            match node.cast::<Expr<'_>>() {
                Some(Expr::List(item)) => {
                    children.push(Value::Content(self.block_markup(item.body())?));
                }
                Some(Expr::Enum(item)) => {
                    name = "enum";
                    if children.is_empty()
                        && let Some(number) = item.number()
                    {
                        named.push(("start".into(), Value::Int(number as i128)));
                    }
                    children.push(Value::Content(self.block_markup(item.body())?));
                }
                Some(Expr::Term(item)) => {
                    name = "terms";
                    let term = self.block_markup(item.term())?;
                    let description = self.block_markup(item.description())?;
                    children.push(Value::array(vec![
                        Value::Content(term),
                        Value::Content(description),
                    ]));
                }
                _ => {}
            }
        }
        let arguments = Arguments {
            positional: children,
            named,
        };
        Ok(self.create(name, arguments))
    }

    /// Create an element, filling in fields from the set rules in scope.
    pub(super) fn create(&self, name: &'static str, arguments: Arguments) -> Value {
        Value::element(
            name,
            elements::fields(name, arguments, self.styles.get(name)),
        )
    }

    fn transform(&mut self, expression: Expr<'_>) -> Outcome<Transform> {
        if let Expr::Set(rule) = expression {
            // The reference converter shows nothing for a conditional rule.
            return Ok(match rule.condition() {
                Some(_) => Transform::Content(content(Vec::new())),
                None => Transform::Style,
            });
        }
        let value = self.expression(expression)?;
        Ok(match value {
            Value::Function(function) => Transform::Function(function),
            other => Transform::Content(other.display()),
        })
    }

    // Code

    /// Evaluate an expression. Show rules apply to any content it yields.
    pub(super) fn expression(&mut self, expression: Expr<'_>) -> Outcome<Value> {
        let value = self.deeper(|this| this.evaluate(expression))?;
        if value.extent().is_excessive() {
            return fail("values nest too deeply or grow too large for the reader");
        }
        match value {
            Value::Content(content) if !self.show_rules.is_empty() => {
                Ok(Value::Content(self.apply_show_rules(content)?))
            }
            value => Ok(value),
        }
    }

    fn evaluate(&mut self, expression: Expr<'_>) -> Outcome<Value> {
        Ok(match expression {
            Expr::None(_) => Value::None,
            Expr::Auto(_) => Value::Auto,
            Expr::Bool(value) => Value::Bool(value.get()),
            Expr::Int(value) => integer(value),
            Expr::Float(value) => Value::Float(value.get()),
            Expr::Str(value) => Value::str(&value.get()),
            Expr::Numeric(value) => {
                let (number, unit) = value.get();
                match unit {
                    ast::Unit::Pt => Value::Length(Length(vec![(number, Unit::Pt)])),
                    ast::Unit::Mm => Value::Length(Length(vec![(number, Unit::Mm)])),
                    ast::Unit::Cm => Value::Length(Length(vec![(number, Unit::Cm)])),
                    ast::Unit::In => Value::Length(Length(vec![(number, Unit::In)])),
                    ast::Unit::Em => Value::Length(Length(vec![(number, Unit::Em)])),
                    ast::Unit::Rad => Value::Angle(number.to_degrees()),
                    ast::Unit::Deg => Value::Angle(number),
                    ast::Unit::Fr => Value::Fraction(number),
                    ast::Unit::Percent => Value::Ratio(number / 100.0),
                }
            }
            Expr::Ident(name) => self.variable(name.get())?,
            Expr::Label(label) => Value::Label(label.get().into()),
            Expr::Raw(raw) => self.raw(raw),
            Expr::Equation(equation) => self.equation(equation)?,
            Expr::Content(block) => Value::Content(self.content_block(block)?),
            Expr::Parenthesized(inner) => self.deeper(|this| this.evaluate(inner.expr()))?,
            Expr::Code(block) => self.block(block.body())?,
            Expr::Array(literal) => self.array(literal)?,
            Expr::Dict(literal) => self.dictionary(literal)?,
            Expr::Unary(unary) => {
                let value = self.expression(unary.expr())?;
                functions::unary(unary.op(), value)?
            }
            Expr::Binary(binary) => self.binary(binary)?,
            Expr::FieldAccess(access) => {
                let target = self.expression(access.target())?;
                functions::field(&target, access.field().get())?
            }
            Expr::FuncCall(call) => self.function_call(call)?,
            Expr::Closure(closure) => self.closure(closure)?,
            Expr::Contextual(contextual) => self.expression(contextual.body())?,
            Expr::Let(binding) => {
                self.binding(binding)?;
                Value::None
            }
            Expr::DestructAssign(assignment) => {
                let value = self.expression(assignment.value())?;
                self.destructure(assignment.pattern(), value, true)?;
                Value::None
            }
            Expr::Set(rule) => {
                self.set_rule(rule)?;
                Value::None
            }
            Expr::Show(rule) => {
                self.show_rule(rule)?;
                Value::None
            }
            Expr::Conditional(conditional) => {
                if self.condition(conditional.condition())? {
                    self.expression(conditional.if_body())?
                } else if let Some(alternative) = conditional.else_body() {
                    self.expression(alternative)?
                } else {
                    Value::None
                }
            }
            Expr::While(repetition) => {
                let mut output = Value::None;
                while self.flow.is_none() && self.condition(repetition.condition())? {
                    let value = self.expression(repetition.body())?;
                    output = self.join(output, value)?;
                    if self.loop_ends() {
                        break;
                    }
                }
                output
            }
            Expr::For(repetition) => self.for_loop(repetition)?,
            Expr::Break(_) => {
                self.flow = Some(Flow::Break);
                Value::None
            }
            Expr::Continue(_) => {
                self.flow = Some(Flow::Continue);
                Value::None
            }
            Expr::Return(result) => {
                let value = match result.body() {
                    Some(body) => Some(self.expression(body)?),
                    None => None,
                };
                self.flow = Some(Flow::Return(value));
                Value::None
            }
            Expr::Import(import) => {
                self.import(import)?;
                Value::None
            }
            Expr::Include(include) => {
                let source = self.expression(include.source())?;
                return deny_module_source(&source, unsupported(include.to_untyped()));
            }
            Expr::Math(math) => Value::Content(self.math(math)?),
            other => return denied(other.to_untyped()),
        })
    }

    fn condition(&mut self, expression: Expr<'_>) -> Outcome<bool> {
        match self.expression(expression)? {
            Value::Bool(value) => Ok(value),
            other => fail(format!("condition is {}, not boolean", other.type_name())),
        }
    }

    /// Handle a pending jump at the end of a loop body.
    fn loop_ends(&mut self) -> bool {
        match self.flow {
            None => false,
            Some(Flow::Continue) => {
                self.flow = None;
                false
            }
            Some(Flow::Break) => {
                self.flow = None;
                true
            }
            Some(Flow::Return(_)) => true,
        }
    }

    fn for_loop(&mut self, repetition: ast::ForLoop<'_>) -> Outcome<Value> {
        let items = match self.expression(repetition.iterable())? {
            Value::Array(items) => items.to_vec(),
            Value::Dict(entries) => entries
                .iter()
                .map(|(key, value)| Value::array(vec![Value::Str(key.clone()), value.clone()]))
                .collect(),
            Value::Str(text) => functions::clusters(&text),
            Value::Bytes(bytes) => bytes
                .iter()
                .map(|byte| Value::Int((*byte).into()))
                .collect(),
            Value::Arguments(arguments, _) => arguments.positional.clone(),
            other => return fail(format!("cannot iterate over {}", other.type_name())),
        };
        let mut output = Value::None;
        for item in items {
            self.spend(1)?;
            self.scopes.push(Scope::new());
            let result = self
                .destructure(repetition.pattern(), item, false)
                .and_then(|()| self.expression(repetition.body()));
            self.scopes.pop();
            output = self.join(output, result?)?;
            if self.loop_ends() {
                break;
            }
        }
        Ok(output)
    }

    fn block(&mut self, code: ast::Code<'_>) -> Outcome<Value> {
        let frame = self.enter();
        let expressions: Vec<_> = code.exprs().collect();
        let result = self.sequence(&expressions);
        self.leave(frame);
        result
    }

    fn sequence(&mut self, expressions: &[Expr<'_>]) -> Outcome<Value> {
        let mut output = Value::None;
        for (index, expression) in expressions.iter().enumerate() {
            if let Expr::Show(rule) = expression
                && rule.selector().is_none()
            {
                let transform = self.transform(rule.transform())?;
                let rest = self.deeper(|this| this.sequence(&expressions[index + 1..]))?;
                let shown = match transform {
                    Transform::Style => Value::None,
                    Transform::Content(replacement) => Value::Content(replacement),
                    Transform::Function(function) => {
                        let arguments = Arguments {
                            positional: vec![Value::Content(rest.display())],
                            named: Vec::new(),
                        };
                        self.call(&function, arguments)?
                    }
                };
                return self.join(output, shown);
            }
            let value = self.expression(*expression)?;
            output = self.join(output, value)?;
            if self.flow.is_some() {
                break;
            }
        }
        Ok(output)
    }

    pub(super) fn join(&mut self, left: Value, right: Value) -> Outcome<Value> {
        self.spend(left.size() + right.size())?;
        Ok(match (left, right) {
            (Value::None, value) | (value, Value::None) => value,
            (Value::Str(left), Value::Str(right)) => Value::str(&format!("{left}{right}")),
            (Value::Array(left), Value::Array(right)) => {
                Value::array(left.iter().chain(right.iter()).cloned().collect())
            }
            (Value::Dict(left), Value::Dict(right)) => merge(&left, &right),
            (left, right) => {
                self.measure(&left)?;
                self.measure(&right)?;
                let mut nodes = left.display().to_vec();
                nodes.extend(right.display().iter().cloned());
                Value::content(nodes)
            }
        })
    }

    fn array(&mut self, literal: ast::Array<'_>) -> Outcome<Value> {
        let mut items = Vec::new();
        for item in literal.items() {
            match item {
                ast::ArrayItem::Pos(expression) => items.push(self.expression(expression)?),
                ast::ArrayItem::Spread(spread) => match self.expression(spread.expr())? {
                    Value::None => {}
                    Value::Array(more) => {
                        self.spend(more.len())?;
                        items.extend(more.iter().cloned());
                    }
                    Value::Arguments(more, _) => {
                        self.spend(more.positional.len())?;
                        items.extend(more.positional.iter().cloned());
                    }
                    other => {
                        return fail(format!("cannot spread {} into array", other.type_name()));
                    }
                },
            }
        }
        Ok(Value::array(items))
    }

    fn dictionary(&mut self, literal: ast::Dict<'_>) -> Outcome<Value> {
        let mut entries: Vec<(Rc<str>, Value)> = Vec::new();
        let insert = |entries: &mut Vec<(Rc<str>, Value)>, key: Rc<str>, value: Value| match entries
            .iter_mut()
            .find(|(existing, _)| *existing == key)
        {
            Some(entry) => entry.1 = value,
            None => entries.push((key, value)),
        };
        for item in literal.items() {
            self.spend(entries.len() / 8)?;
            match item {
                ast::DictItem::Named(named) => {
                    let value = self.expression(named.expr())?;
                    insert(&mut entries, named.name().get().as_str().into(), value);
                }
                ast::DictItem::Keyed(keyed) => {
                    let key = match keyed.key() {
                        Expr::Str(key) => Value::str(&key.get()),
                        // The reference converter uses the name itself.
                        Expr::Parenthesized(inner) if matches!(inner.expr(), Expr::Ident(_)) => {
                            Value::str(inner.expr().to_untyped().text())
                        }
                        other => self.expression(other)?,
                    };
                    let Some(key) = key.text() else {
                        return fail("dictionary keys must be strings");
                    };
                    let value = self.expression(keyed.expr())?;
                    insert(&mut entries, key.into(), value);
                }
                ast::DictItem::Spread(spread) => match self.expression(spread.expr())? {
                    Value::None => {}
                    Value::Dict(more) => {
                        self.spend(more.len())?;
                        for (key, value) in more.iter() {
                            insert(&mut entries, key.clone(), value.clone());
                        }
                    }
                    Value::Arguments(more, _) => {
                        for (key, value) in &more.named {
                            insert(&mut entries, key.clone(), value.clone());
                        }
                    }
                    other => {
                        return fail(format!(
                            "cannot spread {} into dictionary",
                            other.type_name()
                        ));
                    }
                },
            }
        }
        Ok(Value::dict(entries))
    }

    fn binary(&mut self, binary: ast::Binary<'_>) -> Outcome<Value> {
        use ast::BinOp;
        let operator = binary.op();
        let compound = match operator {
            BinOp::Assign => {
                let value = self.expression(binary.rhs())?;
                self.assign(binary.lhs(), value)?;
                return Ok(Value::None);
            }
            BinOp::AddAssign => Some(BinOp::Add),
            BinOp::SubAssign => Some(BinOp::Sub),
            BinOp::MulAssign => Some(BinOp::Mul),
            BinOp::DivAssign => Some(BinOp::Div),
            _ => None,
        };
        let left = self.expression(binary.lhs())?;
        if let Some(operator) = compound {
            let right = self.expression(binary.rhs())?;
            let value = functions::binary(self, operator, left, right)?;
            self.assign(binary.lhs(), value)?;
            return Ok(Value::None);
        }
        match (operator, &left) {
            (BinOp::And, Value::Bool(false)) | (BinOp::Or, Value::Bool(true)) => return Ok(left),
            (BinOp::And | BinOp::Or, Value::Bool(_)) => {}
            (BinOp::And | BinOp::Or, _) => {
                return fail(format!(
                    "Cannot apply '{}' to {}",
                    operator.as_str(),
                    left.type_name()
                ));
            }
            _ => {}
        }
        let right = self.expression(binary.rhs())?;
        functions::binary(self, operator, left, right)
    }

    /// Apply a change to the variable, field or item an expression names.
    fn modify<T>(
        &mut self,
        target: Expr<'_>,
        change: impl FnOnce(&mut Self, &mut Value) -> Outcome<T>,
    ) -> Outcome<T> {
        // The path from the variable outward, in reverse.
        let mut path = Vec::new();
        let mut current = target;
        let name = loop {
            self.spend(1)?;
            match current {
                Expr::Ident(name) => break name.get().clone(),
                Expr::Parenthesized(inner) => current = inner.expr(),
                Expr::FieldAccess(access) => {
                    path.push(Step::Key(access.field().get().as_str().into(), true));
                    current = access.target();
                }
                Expr::FuncCall(call) => {
                    let Expr::FieldAccess(access) = call.callee() else {
                        return fail("Cannot update expression");
                    };
                    let arguments = self.arguments(call.args())?;
                    let step = match (access.field().get().as_str(), arguments.positional.first()) {
                        ("at", Some(Value::Int(index))) => Step::Index(*index),
                        ("at", Some(Value::Str(key))) => Step::Key(key.clone(), true),
                        ("first", _) => Step::Index(0),
                        ("last", _) => Step::Index(-1),
                        _ => return fail("Cannot update expression"),
                    };
                    path.push(step);
                    current = access.target();
                }
                _ => return fail("Cannot update expression"),
            }
        };
        let Some(scope) = self
            .scopes
            .iter()
            .rposition(|scope| scope.contains_key(name.as_str()))
        else {
            return fail(format!("Identifier {name:?} not found"));
        };
        let mut value = self.scopes[scope]
            .get(name.as_str())
            .cloned()
            .unwrap_or(Value::None);
        let result = self.modify_path(&mut value, &path, change)?;
        if value.extent().is_excessive() {
            return fail("values nest too deeply or grow too large for the reader");
        }
        self.scopes[scope].insert(name.as_str().into(), value);
        Ok(result)
    }

    fn modify_path<T>(
        &mut self,
        value: &mut Value,
        path: &[Step],
        change: impl FnOnce(&mut Self, &mut Value) -> Outcome<T>,
    ) -> Outcome<T> {
        let Some((step, rest)) = path.split_last() else {
            return change(self, value);
        };
        self.deeper(|this| {
            this.spend(value.size())?;
            match (step, &*value) {
                (Step::Key(key, create), Value::Dict(entries)) => {
                    let mut entries = entries.to_vec();
                    let index = match entries.iter().position(|(name, _)| name == key) {
                        Some(index) => index,
                        None if *create && rest.is_empty() => {
                            entries.push((key.clone(), Value::None));
                            entries.len() - 1
                        }
                        None => return fail(format!("dictionary has no key {key:?}")),
                    };
                    let result = this.modify_path(&mut entries[index].1, rest, change)?;
                    *value = Value::dict(entries);
                    Ok(result)
                }
                (Step::Index(index), Value::Array(items)) => {
                    let mut items = items.to_vec();
                    let Some(index) = functions::position(*index, items.len()) else {
                        return fail("array index out of bounds");
                    };
                    let Some(item) = items.get_mut(index) else {
                        return fail("array index out of bounds");
                    };
                    let result = this.modify_path(item, rest, change)?;
                    *value = Value::array(items);
                    Ok(result)
                }
                _ => fail(format!("Cannot update {}", value.type_name())),
            }
        })
    }

    fn assign(&mut self, target: Expr<'_>, value: Value) -> Outcome<()> {
        self.modify(target, |_, place| {
            *place = value;
            Ok(())
        })
    }

    fn binding(&mut self, binding: ast::LetBinding<'_>) -> Outcome<()> {
        let value = match binding.init() {
            Some(expression) => self.expression(expression)?,
            None => Value::None,
        };
        match binding.kind() {
            ast::LetBindingKind::Closure(name) => {
                self.define(name.get(), value);
                Ok(())
            }
            ast::LetBindingKind::Normal(pattern) => self.destructure(pattern, value, false),
        }
    }

    fn destructure(
        &mut self,
        pattern: ast::Pattern<'_>,
        value: Value,
        existing: bool,
    ) -> Outcome<()> {
        match pattern {
            ast::Pattern::Placeholder(_) => Ok(()),
            ast::Pattern::Parenthesized(inner) => {
                self.deeper(|this| this.destructure(inner.pattern(), value, existing))
            }
            ast::Pattern::Normal(Expr::Ident(name)) if !existing => {
                self.define(name.get(), value);
                Ok(())
            }
            ast::Pattern::Normal(expression) => self.assign(expression, value),
            ast::Pattern::Destructuring(destructuring) => {
                self.deeper(|this| this.destructure_items(destructuring, &value, existing))
            }
        }
    }

    fn destructure_items(
        &mut self,
        destructuring: ast::Destructuring<'_>,
        value: &Value,
        existing: bool,
    ) -> Outcome<()> {
        let items: Vec<_> = destructuring.items().collect();
        self.spend(items.len() + value.size())?;
        let sink = |this: &mut Self, spread: ast::Spread<'_>, rest: Value| match spread.sink_expr()
        {
            Some(Expr::Ident(name)) if !existing => {
                this.define(name.get(), rest);
                Ok(())
            }
            Some(expression) => this.assign(expression, rest),
            None => Ok(()),
        };
        match value {
            Value::Array(values) => {
                let fixed = items
                    .iter()
                    .filter(|item| !matches!(item, ast::DestructuringItem::Spread(_)))
                    .count();
                if values.len() < fixed || (values.len() > fixed && fixed == items.len()) {
                    return fail("array does not have the number of elements in the pattern");
                }
                let mut position = 0;
                for item in items {
                    match item {
                        ast::DestructuringItem::Pattern(pattern) => {
                            self.destructure(pattern, values[position].clone(), existing)?;
                            position += 1;
                        }
                        ast::DestructuringItem::Named(_) => {
                            return fail("cannot destructure named pattern from an array");
                        }
                        ast::DestructuringItem::Spread(spread) => {
                            let end = position + values.len() - fixed;
                            let rest = Value::array(values[position..end].to_vec());
                            sink(self, spread, rest)?;
                            position = end;
                        }
                    }
                }
                Ok(())
            }
            Value::Dict(entries) => {
                let mut rest = entries.to_vec();
                let mut take = |key: &str| {
                    let index = rest.iter().position(|(name, _)| **name == *key)?;
                    Some(rest.remove(index).1)
                };
                let mut spreads = Vec::new();
                for item in items {
                    match item {
                        ast::DestructuringItem::Pattern(ast::Pattern::Normal(
                            expression @ Expr::Ident(name),
                        )) => {
                            let Some(value) = take(name.get()) else {
                                return fail(format!("dictionary has no key {:?}", name.get()));
                            };
                            let pattern = ast::Pattern::Normal(expression);
                            self.destructure(pattern, value, existing)?;
                        }
                        ast::DestructuringItem::Named(named) => {
                            let Some(value) = take(named.name().get()) else {
                                return fail("dictionary does not have the key in the pattern");
                            };
                            self.destructure(named.pattern(), value, existing)?;
                        }
                        ast::DestructuringItem::Spread(spread) => spreads.push(spread),
                        ast::DestructuringItem::Pattern(_) => {
                            return fail("cannot destructure unnamed pattern from dictionary");
                        }
                    }
                }
                for spread in spreads {
                    sink(self, spread, Value::dict(rest.clone()))?;
                }
                Ok(())
            }
            other => fail(format!("cannot destructure {}", other.type_name())),
        }
    }

    fn set_rule(&mut self, rule: ast::SetRule<'_>) -> Outcome<()> {
        if let Some(condition) = rule.condition()
            && !self.condition(condition)?
        {
            return Ok(());
        }
        let name = match self.expression(rule.target())? {
            Value::Function(Function::Element(name)) => name,
            _ => return fail("only element functions can be used in set rules"),
        };
        let arguments = self.arguments(rule.args())?;
        let fields = elements::fields(name, arguments, None);
        self.spend(self.styles.len() + fields.len())?;
        let styles = Rc::make_mut(&mut self.styles).entry(name).or_default();
        for (field, value) in fields {
            if !matches!(&value, Value::Array(items) if items.is_empty()) {
                styles.set(field, value);
            }
        }
        Ok(())
    }

    fn show_rule(&mut self, rule: ast::ShowRule<'_>) -> Outcome<()> {
        let Some(selector) = rule.selector() else {
            // Only reachable where nothing follows the rule.
            self.transform(rule.transform())?;
            return Ok(());
        };
        let selector = self.expression(selector)?;
        let Some(selector) = Selector::from_value(&selector) else {
            return fail(format!("could not convert {} to selector", selector.repr()));
        };
        let transform = self.transform(rule.transform())?;
        self.spend(self.show_rules.len())?;
        self.show_rules.push(Rc::new(ShowRule {
            selector,
            transform,
            active: Cell::new(true),
        }));
        Ok(())
    }

    fn import(&mut self, import: ast::ModuleImport<'_>) -> Outcome<()> {
        let module = match self.expression(import.source())? {
            Value::Module(module) => module,
            source => return deny_module_source(&source, unsupported(import.to_untyped())),
        };
        if let Some(name) = import.new_name() {
            self.define(name.get(), Value::Module(module));
        } else if import.imports().is_none() {
            self.define(module.name(), Value::Module(module));
        }
        match import.imports() {
            None => {}
            Some(ast::Imports::Wildcard) => {
                for name in functions::member_names(module) {
                    self.spend(1)?;
                    if let Some(value) = functions::member(module, name) {
                        self.define(name, value);
                    }
                }
            }
            Some(ast::Imports::Items(items)) => {
                for item in items.iter() {
                    let mut value = Value::Module(module);
                    for name in item.path().iter() {
                        value = functions::field(&value, name.get())?;
                    }
                    self.define(item.bound_name().get(), value);
                }
            }
        }
        Ok(())
    }

    // Functions

    fn closure(&mut self, closure: ast::Closure<'_>) -> Outcome<Value> {
        let mut defaults = Vec::new();
        for param in closure.params().children() {
            if let ast::Param::Named(named) = param {
                let value = self.expression(named.expr())?;
                defaults.push((Rc::from(named.name().get().as_str()), value));
            }
        }
        let node = closure.to_untyped();
        let mut captured = BTreeMap::new();
        let mut stack: Vec<_> = node.children().collect();
        while let Some(current) = stack.pop() {
            self.spend(1)?;
            if matches!(current.kind(), SyntaxKind::Ident | SyntaxKind::MathIdent)
                && !captured.contains_key(current.text().as_str())
                && let Some(value) = self.local(current.text())
            {
                captured.insert(Rc::from(current.text().as_str()), value);
            }
            stack.extend(current.children());
        }
        let defaults_and_captured = captured
            .values()
            .chain(defaults.iter().map(|(_, value)| value));
        let extent = enclosing(defaults_and_captured.map(Value::extent));
        Ok(Value::Function(Function::Closure(Rc::new(Closure {
            name: closure.name().map(|name| name.get().as_str().into()),
            node: node.clone(),
            defaults,
            captured,
            extent,
        }))))
    }

    pub(super) fn arguments(&mut self, arguments: ast::Args<'_>) -> Outcome<Arguments> {
        let mut output = Arguments::default();
        for argument in arguments.items() {
            match argument {
                ast::Arg::Pos(expression) => {
                    let value = self.expression(expression)?;
                    output.positional.push(value);
                }
                ast::Arg::Named(named) => {
                    let value = self.expression(named.expr())?;
                    output.set(named.name().get().as_str().into(), value);
                }
                ast::Arg::Spread(spread) => {
                    let value = self.expression(spread.expr())?;
                    self.spread(&mut output, &value)?;
                }
            }
        }
        Ok(output)
    }

    pub(super) fn spread(&mut self, output: &mut Arguments, value: &Value) -> Outcome<()> {
        self.spend(value.size())?;
        match value {
            Value::None => {}
            Value::Array(items) => output.positional.extend(items.iter().cloned()),
            Value::Dict(entries) => {
                for (key, value) in entries.iter() {
                    output.set(key.clone(), value.clone());
                }
            }
            Value::Arguments(more, _) => {
                self.spend(more.positional.len() + more.named.len())?;
                output.positional.extend(more.positional.iter().cloned());
                for (key, value) in &more.named {
                    output.set(key.clone(), value.clone());
                }
            }
            other => return fail(format!("cannot spread {}", other.type_name())),
        }
        Ok(())
    }

    fn function_call(&mut self, call: ast::FuncCall<'_>) -> Outcome<Value> {
        if let Expr::FieldAccess(access) = call.callee() {
            let name = access.field().get().as_str();
            if functions::MUTATING.contains(&name) && self.is_place(access.target()) {
                let arguments = self.arguments(call.args())?;
                return self.modify(access.target(), |this, value| {
                    functions::mutate(this, value, name, arguments)
                });
            }
        }
        let callee = self.expression(call.callee())?;
        let arguments = self.arguments(call.args())?;
        match callee {
            Value::Function(function) => self.call(&function, arguments),
            Value::Type(name) => {
                self.spend(arguments.extent().weight())?;
                functions::construct(self, name, arguments)
            }
            Value::Symbol(symbol) if symbol.accent => {
                let mut fields = BTreeMap::from([("accent".into(), Value::Symbol(symbol))]);
                if let Some(base) = arguments.positional.first() {
                    fields.insert("base".into(), Value::Content(base.display()));
                }
                Ok(Value::element("math.accent", fields))
            }
            // A symbol such as `rect` hides the function of that name in math.
            Value::Symbol(symbol) if self.math => {
                let mut nodes = vec![Node::Text(symbol.text), Node::Text("(".into())];
                for (index, value) in arguments.positional.iter().enumerate() {
                    if index > 0 {
                        nodes.push(Node::Text(",".into()));
                    }
                    self.spend(value.size())?;
                    nodes.extend(value.display().iter().cloned());
                }
                nodes.push(Node::Text(")".into()));
                Ok(Value::content(nodes))
            }
            _ => fail("Attempt to call a non-function"),
        }
    }

    /// Whether an expression starts from a variable holding a collection.
    fn is_place(&self, expression: Expr<'_>) -> bool {
        let mut current = expression;
        loop {
            match current {
                Expr::Ident(name) => {
                    return matches!(
                        self.local(name.get()),
                        Some(Value::Array(_) | Value::Dict(_))
                    );
                }
                Expr::Parenthesized(inner) => current = inner.expr(),
                Expr::FieldAccess(access) => current = access.target(),
                Expr::FuncCall(call) => match call.callee() {
                    Expr::FieldAccess(access) => current = access.target(),
                    _ => return false,
                },
                _ => return false,
            }
        }
    }

    pub(super) fn call(&mut self, function: &Function, arguments: Arguments) -> Outcome<Value> {
        self.spend(arguments.positional.len() + arguments.named.len())?;
        if matches!(function, Function::Builtin(_) | Function::Method(..)) {
            for value in &arguments.positional {
                self.measure(value)?;
            }
        }
        self.deeper(|this| match function {
            Function::Element(name) => Ok(this.create(name, arguments)),
            Function::Builtin(builtin) => (builtin.run)(this, arguments),
            Function::Method(target, _) => functions::method(this, &target.0, target.1, arguments),
            Function::With(inner, _) => {
                let mut combined = inner.1.clone();
                combined.positional.extend(arguments.positional);
                for (key, value) in arguments.named {
                    combined.set(key, value);
                }
                this.call(&inner.0, combined)
            }
            Function::Where(selector) => match &**selector {
                Selector::Element(name, _) => Ok(this.create(name, arguments)),
                _ => fail("Attempt to call a non-function"),
            },
            Function::Closure(closure) => this.call_closure(closure, arguments),
        })
    }

    fn call_closure(&mut self, closure: &Rc<Closure>, arguments: Arguments) -> Outcome<Value> {
        let Some(syntax) = closure.node.cast::<ast::Closure<'_>>() else {
            return fail("Attempt to call a non-function");
        };
        self.spend(closure.captured.len())?;
        let mut captured = closure.captured.clone();
        if let Some(name) = &closure.name {
            captured.insert(
                name.clone(),
                Value::Function(Function::Closure(closure.clone())),
            );
        }
        let caller = std::mem::replace(&mut self.scopes, vec![captured, Scope::new()]);
        let styles = self.styles.clone();
        let show_rules = self.show_rules.clone();
        let math = std::mem::replace(&mut self.math, false);
        // Counters a function changes are its own in the reference converter.
        let counters = self.counters.clone();
        self.spend(counters.len())?;
        self.calls += 1;
        let result = self
            .bind_parameters(closure, syntax.params(), arguments)
            .and_then(|()| self.expression(syntax.body()));
        self.calls -= 1;
        self.scopes = caller;
        self.math = math;
        self.counters = counters;
        self.styles = styles;
        self.show_rules = show_rules;
        let value = result?;
        Ok(match self.flow.take() {
            Some(Flow::Return(Some(returned))) => returned,
            _ => value,
        })
    }

    fn bind_parameters(
        &mut self,
        closure: &Closure,
        parameters: ast::Params<'_>,
        arguments: Arguments,
    ) -> Outcome<()> {
        let parameters: Vec<_> = parameters.children().collect();
        let after_sink = |index: usize| {
            parameters[index..]
                .iter()
                .filter(|parameter| matches!(parameter, ast::Param::Pos(_)))
                .count()
        };
        let mut positional = arguments.positional.into_iter();
        let mut named = arguments.named;
        for parameter in &parameters {
            if let ast::Param::Named(parameter) = parameter {
                let name = parameter.name().get();
                let given = named.iter().position(|(key, _)| **key == **name);
                let value = match given {
                    Some(index) => named.remove(index).1,
                    None => closure
                        .defaults
                        .iter()
                        .find(|(key, _)| **key == **name)
                        .map_or(Value::None, |(_, value)| value.clone()),
                };
                self.define(name, value);
            }
        }
        for (index, parameter) in parameters.iter().enumerate() {
            match parameter {
                ast::Param::Named(_) => {}
                ast::Param::Pos(pattern) => {
                    let Some(value) = positional.next() else {
                        return fail("missing argument for a function parameter");
                    };
                    self.destructure(*pattern, value, false)?;
                }
                ast::Param::Spread(spread) => {
                    let count = positional.len().saturating_sub(after_sink(index));
                    let rest = Arguments {
                        positional: positional.by_ref().take(count).collect(),
                        named: std::mem::take(&mut named),
                    };
                    if let Some(name) = spread.sink_ident() {
                        let extent = rest.extent();
                        self.define(name.get(), Value::Arguments(Rc::new(rest), extent));
                    }
                }
            }
        }
        Ok(())
    }

    /// Evaluate source given to `eval`.
    pub(super) fn evaluate_source(
        &mut self,
        source: &str,
        mode: &str,
        scope: Vec<(Rc<str>, Value)>,
    ) -> Outcome<Value> {
        self.spend(source.len())?;
        super::check_nesting(source).map_err(Failure::from)?;
        let root = match mode {
            "markup" => typst_syntax::parse(source),
            "math" => typst_syntax::parse_math(source),
            _ => typst_syntax::parse_code(source),
        };
        if let Some(error) = root.errors().first() {
            return fail(format!("eval: {}", error.message));
        }
        super::check_tree_limits(&root).map_err(Failure::from)?;
        let caller = std::mem::replace(&mut self.scopes, vec![scope.into_iter().collect()]);
        let frame = self.enter();
        let result = if let Some(markup) = root.cast::<ast::Markup<'_>>() {
            self.document(markup).map(Value::Content)
        } else if let Some(math) = root.cast::<ast::Math<'_>>() {
            self.math(math).map(Value::Content)
        } else if let Some(code) = root.cast::<ast::Code<'_>>() {
            self.block(code)
        } else {
            fail("eval: unexpected syntax")
        };
        self.leave(frame);
        self.scopes = caller;
        result
    }
}

enum Step {
    /// A dictionary key, and whether assigning to it may create it.
    Key(Rc<str>, bool),
    Index(i128),
}

#[derive(Default)]
struct MarkupWriter {
    nodes: Vec<Node>,
    text: String,
    /// The last token was ordinary text, so a quote after it is an apostrophe.
    previous_text: bool,
}

impl MarkupWriter {
    fn flush(&mut self, evaluator: &mut Evaluator) -> Outcome<()> {
        if self.text.is_empty() {
            return Ok(());
        }
        let style = evaluator.styles.get("text");
        let nodes = if evaluator.math {
            split_words(&self.text)
                .map(|word| elements::styled_text(word, style))
                .collect()
        } else {
            vec![elements::styled_text(&self.text, style)]
        };
        self.text.clear();
        self.show(evaluator, Value::content(nodes))
    }

    fn show(&mut self, evaluator: &mut Evaluator, value: Value) -> Outcome<()> {
        evaluator.measure(&value)?;
        let shown = evaluator.apply_show_rules(value.display())?;
        self.append(evaluator, &shown)
    }

    fn append(&mut self, evaluator: &mut Evaluator, content: &Content) -> Outcome<()> {
        evaluator.spend(content.len())?;
        self.nodes.extend(content.iter().cloned());
        Ok(())
    }

    fn element(
        &mut self,
        evaluator: &mut Evaluator,
        name: &'static str,
        field: &str,
        value: Value,
    ) -> Outcome<()> {
        let element = Element::new(name, BTreeMap::from([(field.into(), value)]));
        self.show(evaluator, Value::content(vec![Node::Element(element)]))
    }
}

/// Words and the blanks between them.
fn split_words(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let end = rest
            .find(|character: char| character.is_whitespace() != first.is_whitespace())
            .unwrap_or(rest.len());
        let (word, tail) = rest.split_at(end);
        rest = tail;
        Some(word)
    })
}

fn link_element(url: &str) -> Value {
    Value::element(
        "link",
        BTreeMap::from([
            ("dest".into(), Value::str(url)),
            (
                "body".into(),
                Value::Content(super::value::text_content(url)),
            ),
        ]),
    )
}

/// Whether a straight quote becomes an opening quotation mark.
fn opens_quote(writer: &MarkupWriter, double: bool, next: Option<&SyntaxNode>) -> bool {
    if writer.text.ends_with([' ', '\n']) {
        return true;
    }
    if writer.previous_text && !double {
        return false;
    }
    next.is_some_and(|next| match next.kind() {
        SyntaxKind::Text | SyntaxKind::Escape => !next
            .text()
            .trim_start_matches('\\')
            .starts_with([')', '.', ',', ';', ':', '!', '?', ']']),
        _ => false,
    })
}

fn is_gap(node: &SyntaxNode) -> bool {
    matches!(node.kind(), SyntaxKind::Space | SyntaxKind::Parbreak)
}

/// Skip a space that is not a line ending.
fn skip_blank(nodes: &[&SyntaxNode], index: usize) -> usize {
    match nodes.get(index) {
        Some(node) if node.kind() == SyntaxKind::Space && !node.text().contains('\n') => index + 1,
        _ => index,
    }
}

/// Skip the line endings that finish a heading or list.
fn skip_lines(nodes: &[&SyntaxNode], mut index: usize) -> usize {
    while nodes.get(index).is_some_and(|node| {
        node.kind() == SyntaxKind::Parbreak
            || (node.kind() == SyntaxKind::Space && node.text().contains('\n'))
    }) {
        index += 1;
    }
    index
}

/// Number of nodes in the list that starts at the first one. A comment ends
/// the list.
fn list_length(nodes: &[&SyntaxNode]) -> usize {
    let kind = nodes[0].kind();
    let mut length = 1;
    for (index, node) in nodes.iter().enumerate().skip(1) {
        match node.kind() {
            other if other == kind => length = index + 1,
            SyntaxKind::Space | SyntaxKind::Parbreak => {}
            _ => break,
        }
    }
    length
}

pub(super) fn source_text(node: &SyntaxNode) -> String {
    let mut output = String::new();
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        if current.children().len() == 0 {
            output.push_str(current.text());
        } else {
            stack.extend(current.children().rev());
        }
    }
    output
}

fn integer(value: ast::Int<'_>) -> Value {
    let text = value.to_untyped().text();
    match text.parse::<i128>() {
        Ok(number) => Value::Int(number),
        Err(_) => Value::Int(value.get().into()),
    }
}

/// Reject syntax that needs files or packages, or that is not supported.
fn denied<T>(node: &SyntaxNode) -> Outcome<T> {
    fail(unsupported(node))
}

fn unsupported(node: &SyntaxNode) -> String {
    let source: String = source_text(node).chars().take(200).collect();
    format!("unsupported or unsafe Typst syntax: {source:?}")
}

pub(super) fn merge(left: &[(Rc<str>, Value)], right: &[(Rc<str>, Value)]) -> Value {
    let mut entries = left.to_vec();
    for (key, value) in right {
        match entries.iter_mut().find(|(existing, _)| existing == key) {
            Some(entry) => entry.1 = value.clone(),
            None => entries.push((key.clone(), value.clone())),
        }
    }
    Value::Dict(dict(entries))
}

pub(super) fn items(value: &Value) -> Outcome<Array> {
    match value {
        Value::Array(items) => Ok(items.clone()),
        Value::Arguments(arguments, _) => Ok(array(arguments.positional.clone())),
        other => fail(format!("could not convert {} to array", other.type_name())),
    }
}
