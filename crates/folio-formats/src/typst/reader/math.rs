//! Evaluation of math markup to content.
use super::eval::{Evaluator, Outcome, fail, source_text};
use super::functions;
use super::value::{Arguments, Content, Module, Node, Value, content, text_content};
use std::collections::BTreeMap;
use typst_syntax::ast::{self, AstNode, Expr};
use typst_syntax::{SyntaxKind, SyntaxNode};

/// Whether blanks touch an expression, which strings in math show.
#[derive(Clone, Copy, Default)]
struct Blanks {
    before: bool,
    after: bool,
}

impl Evaluator {
    pub(super) fn equation(&mut self, equation: ast::Equation<'_>) -> Outcome<Value> {
        let outer = std::mem::replace(&mut self.math, true);
        let children: Vec<_> = equation.to_untyped().children().collect();
        let blank = |index: Option<usize>| {
            index
                .and_then(|index| children.get(index))
                .is_some_and(|node| node.kind() == SyntaxKind::Space)
        };
        let edges = Blanks {
            before: blank(Some(1)),
            after: blank(children.len().checked_sub(2)),
        };
        let nodes: Vec<_> = equation.body().to_untyped().children().collect();
        let body = self.math_nodes(&nodes, edges);
        self.math = outer;
        let arguments = Arguments {
            positional: Vec::new(),
            named: vec![
                ("block".into(), Value::Bool(equation.block())),
                ("numbering".into(), Value::None),
                ("body".into(), Value::Content(body?)),
            ],
        };
        Ok(self.create("math.equation", arguments))
    }

    pub(super) fn math(&mut self, math: ast::Math<'_>) -> Outcome<Content> {
        let node = math.to_untyped();
        // Blanks next to the delimiters are siblings of the body.
        self.math_nodes(&node.children().collect::<Vec<_>>(), Blanks::default())
    }

    fn math_nodes(&mut self, nodes: &[&SyntaxNode], edges: Blanks) -> Outcome<Content> {
        let mut output = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            // A sign joins the parentheses it touches, as a function would.
            let sign = index
                .checked_sub(1)
                .and_then(|index| nodes.get(index))
                .filter(|sign| {
                    sign.kind() == SyntaxKind::MathShorthand
                        && matches!(sign.text().as_str(), "-" | "*")
                        && starts_with_parenthesis(node)
                })
                .and_then(|_| output.pop());
            let is_blank = |node: &&SyntaxNode| node.kind() == SyntaxKind::Space;
            let blanks = Blanks {
                before: match index {
                    0 => edges.before,
                    // A line break takes the blank after it.
                    index if index > 1 && nodes[index - 2].kind() == SyntaxKind::Linebreak => false,
                    index => nodes.get(index - 1).is_some_and(is_blank),
                },
                after: match nodes.get(index + 1) {
                    None => edges.after,
                    next => next.is_some_and(is_blank),
                },
            };
            if node.kind() == SyntaxKind::MathText
                && node.text() == "|"
                && index > 1
                && index + 2 < nodes.len()
                && blanks.before
                && blanks.after
            {
                output.push(Node::Text("\u{a0}|\u{a0}".into()));
                continue;
            }
            let shown = match (sign, node.cast::<Expr<'_>>()) {
                (Some(sign), Some(Expr::MathFrac(fraction))) => {
                    self.fraction(fraction, blanks, Some(sign))?
                }
                (Some(sign), Some(Expr::MathAttach(attach))) => {
                    self.attach(attach, blanks, Some(sign))?
                }
                (sign, _) => {
                    output.extend(sign);
                    self.math_node(node, blanks)?
                }
            };
            self.spend(shown.len() + 1)?;
            output.extend(shown.iter().cloned());
        }
        Ok(content(output))
    }

    fn math_node(&mut self, node: &SyntaxNode, blanks: Blanks) -> Outcome<Content> {
        let Some(expression) = node.cast::<Expr<'_>>() else {
            return Ok(content(Vec::new()));
        };
        let shown = self.deeper(|this| this.math_expression(expression, blanks))?;
        self.apply_show_rules(shown)
    }

    fn math_expression(&mut self, expression: Expr<'_>, blanks: Blanks) -> Outcome<Content> {
        let fields = |entries: Vec<(&str, Value)>| -> BTreeMap<std::rc::Rc<str>, Value> {
            entries
                .into_iter()
                .map(|(name, value)| (name.into(), value))
                .collect()
        };
        Ok(match expression {
            Expr::Space(_) => content(Vec::new()),
            Expr::Math(math) => {
                self.math_nodes(&math.to_untyped().children().collect::<Vec<_>>(), blanks)?
            }
            Expr::MathText(text) => text_content(text.to_untyped().text()),
            Expr::Text(text) => text_content(text.get()),
            Expr::MathShorthand(shorthand) => {
                text_content(shorthand.get().encode_utf8(&mut [0; 4]))
            }
            Expr::Shorthand(shorthand) => text_content(shorthand.get().encode_utf8(&mut [0; 4])),
            Expr::Escape(escape) => text_content(escape.get().encode_utf8(&mut [0; 4])),
            Expr::Str(text) if text.to_untyped().text().starts_with('"') => {
                let mut shown = text.get().to_string();
                if blanks.before {
                    shown.insert(0, ' ');
                }
                if blanks.after {
                    shown.push(' ');
                }
                text_content(&shown)
            }
            Expr::Linebreak(_) => super::elements::single("linebreak").display(),
            Expr::MathAlignPoint(_) => super::elements::single("math.alignpoint").display(),
            Expr::MathIdent(name) => self.math_variable(name.get())?.display(),
            Expr::MathPrimes(primes) => {
                self.spend(primes.count())?;
                content(vec![Node::Text("'".into()); primes.count()])
            }
            Expr::MathDelimited(delimited) => {
                let nodes: Vec<_> = delimited.to_untyped().children().collect();
                let body = self.math_nodes(&nodes, Blanks::default())?;
                let open = source_text(delimited.open().to_untyped());
                let close = source_text(delimited.close().to_untyped());
                if matches!(
                    (open.as_str(), close.as_str()),
                    ("(", ")") | ("[", "]") | ("{", "}")
                ) {
                    let body = Value::array(vec![Value::Content(body)]);
                    Value::element("math.lr", fields(vec![("body", body)])).display()
                } else {
                    body
                }
            }
            Expr::MathAttach(attach) => self.attach(attach, blanks, None)?,
            Expr::MathFrac(fraction) => self.fraction(fraction, blanks, None)?,
            Expr::MathRoot(root) => {
                let radicand = self.without_parentheses(root.radicand(), blanks)?;
                match root.index() {
                    // The reference converter takes the radicand as the index.
                    None => Value::element(
                        "math.root",
                        fields(vec![("index", Value::Content(radicand))]),
                    )
                    .display(),
                    Some(index) => {
                        let sign = if index == 3 { "∛" } else { "∜" };
                        let mut nodes = vec![Node::Text(sign.into())];
                        nodes.extend(radicand.iter().cloned());
                        content(nodes)
                    }
                }
            }
            Expr::FuncCall(call) if !is_code_call(call) => self.math_call(call)?,
            Expr::FieldAccess(access) if is_math_name(access.target()) => {
                self.math_name(Expr::FieldAccess(access))?.display()
            }
            other => {
                let value = self.expression(other)?;
                value.display()
            }
        })
    }

    /// Scripts apply one after another, so `a_1_2` puts 2 on all of `a_1`,
    /// and primes after a script do not belong to it.
    fn attach(
        &mut self,
        attach: ast::MathAttach<'_>,
        blanks: Blanks,
        sign: Option<Node>,
    ) -> Outcome<Content> {
        let before = Blanks {
            after: false,
            ..blanks
        };
        let mut nodes = self.math_node(attach.base().to_untyped(), before)?.to_vec();
        if let Some(sign) = sign {
            nodes.insert(0, sign);
        }
        if let Some(primes) = attach.primes() {
            self.spend(primes.count())?;
            nodes.extend(vec![Node::Text("'".into()); primes.count()]);
        }
        let mut start = match attach.primes() {
            Some(_) => nodes.len().saturating_sub(1),
            None => 0,
        };
        let mut pending = vec![(attach, blanks)];
        while let Some((current, blanks)) = pending.pop() {
            let mut fields = BTreeMap::new();
            let mut marks = Vec::new();
            for (name, script) in [("b", current.bottom()), ("t", current.top())] {
                let Some(mut script) = script else {
                    fields.insert(name.into(), Value::None);
                    continue;
                };
                let before = preceded_by_blank(current.to_untyped(), script);
                if let Expr::MathAttach(inner) = script {
                    self.spend(1)?;
                    script = inner.base();
                    if let Some(primes) = inner.primes() {
                        self.spend(primes.count())?;
                        marks.extend(vec![Node::Text("'".into()); primes.count()]);
                    }
                    pending.push((inner, blanks));
                }
                let blanks = Blanks { before, ..blanks };
                let shown = self.without_parentheses(script, blanks)?;
                fields.insert(name.into(), Value::Content(shown));
            }
            if fields.values().all(|value| matches!(value, Value::None)) {
                continue;
            }
            let base = nodes.split_off(start.min(nodes.len()));
            fields.insert("base".into(), Value::content(base));
            nodes.extend(
                Value::element("math.attach", fields)
                    .display()
                    .iter()
                    .cloned(),
            );
            start = nodes.len() - 1;
            if !marks.is_empty() {
                nodes.append(&mut marks);
                start = nodes.len() - 1;
            }
        }
        Ok(content(nodes))
    }

    fn fraction(
        &mut self,
        fraction: ast::MathFrac<'_>,
        blanks: Blanks,
        sign: Option<Node>,
    ) -> Outcome<Content> {
        let (numerator, denominator) = (fraction.num(), fraction.denom());
        let start = Blanks {
            after: false,
            ..blanks
        };
        let end = Blanks {
            before: false,
            ..blanks
        };
        // A root sign takes the whole fraction.
        let root = match numerator {
            Expr::MathRoot(root) if root.index().is_none() => Some(root.radicand()),
            _ => None,
        };
        let mut nodes = Vec::new();
        let mut top = if let Some(sign) = sign {
            let inner = self.without_parentheses(numerator, Blanks::default())?;
            let mut body = vec![Node::Text("(".into())];
            body.extend(inner.iter().cloned());
            body.push(Node::Text(")".into()));
            let body = Value::array(vec![Value::content(body)]);
            let group = Value::element("math.lr", BTreeMap::from([("body".into(), body)]));
            let mut top = vec![sign];
            top.extend(group.display().iter().cloned());
            top
        } else if let Some((name, argument)) = separate_argument(numerator) {
            nodes = self.math_node(name, start)?.to_vec();
            self.without_parentheses(argument, Blanks::default())?
                .to_vec()
        } else {
            self.without_parentheses(root.unwrap_or(numerator), start)?
                .to_vec()
        };
        // Only the last prime of the numerator is part of the fraction.
        if let Expr::MathAttach(attach) = numerator
            && attach.top().is_none()
            && attach.bottom().is_none()
            && let Some(last) = top.pop()
        {
            nodes = std::mem::replace(&mut top, vec![last]);
        }
        let mut marks = Vec::new();
        let bottom = match denominator {
            Expr::MathAttach(attach) if attach.top().is_none() && attach.bottom().is_none() => {
                let count = attach.primes().map_or(0, ast::MathPrimes::count);
                self.spend(count)?;
                marks = vec![Node::Text("'".into()); count];
                self.without_parentheses(attach.base(), end)?
            }
            other => self.without_parentheses(other, end)?,
        };
        let mut element = Value::element(
            "math.frac",
            BTreeMap::from([
                ("num".into(), Value::content(top)),
                ("denom".into(), Value::Content(bottom)),
            ]),
        );
        if root.is_some() {
            element = Value::element("math.root", BTreeMap::from([("index".into(), element)]));
        }
        nodes.extend(element.display().iter().cloned());
        nodes.append(&mut marks);
        Ok(content(nodes))
    }

    fn without_parentheses(&mut self, expression: Expr<'_>, blanks: Blanks) -> Outcome<Content> {
        if let Expr::MathDelimited(delimited) = expression
            && source_text(delimited.open().to_untyped()) == "("
            && source_text(delimited.close().to_untyped()) == ")"
        {
            let children: Vec<_> = delimited.to_untyped().children().collect();
            let inner = children
                .get(1..children.len().saturating_sub(1))
                .unwrap_or_default();
            return self.math_nodes(inner, Blanks::default());
        }
        self.math_node(expression.to_untyped(), blanks)
    }

    pub(super) fn math_variable(&mut self, name: &str) -> Outcome<Value> {
        self.local(name)
            .or_else(|| functions::member(Module::Math, name))
            .or_else(|| functions::member(Module::Sym, name))
            .or_else(|| functions::member(Module::Std, name))
            .map_or_else(|| fail(format!("Identifier {name:?} not found")), Ok)
    }

    fn math_name(&mut self, expression: Expr<'_>) -> Outcome<Value> {
        self.deeper(|this| match expression {
            Expr::MathIdent(name) => this.math_variable(name.get()),
            Expr::FieldAccess(access) => {
                let target = this.math_name(access.target())?;
                functions::field(&target, access.field().get())
            }
            other => this
                .math_node(other.to_untyped(), Blanks::default())
                .map(Value::Content),
        })
    }

    fn math_call(&mut self, call: ast::FuncCall<'_>) -> Outcome<Content> {
        let callee = self.math_name(call.callee())?;
        let is_accent = matches!(&callee, Value::Symbol(symbol) if symbol.accent);
        if !is_accent && !matches!(callee, Value::Function(_)) {
            // Not callable: the arguments are ordinary parenthesized math.
            let mut nodes = callee.display().to_vec();
            self.flat_arguments(call.args().to_untyped(), &mut nodes)?;
            return Ok(content(nodes));
        }
        let mut arguments = self.math_arguments(call.args())?;
        if matches!(
            callee,
            Value::Function(super::value::Function::Element("math.lr"))
        ) {
            // `lr` takes everything between its parentheses, commas included.
            let mut nodes = Vec::new();
            for (index, value) in arguments.positional.iter().enumerate() {
                if index > 0 {
                    nodes.push(Node::Text(",".into()));
                }
                self.spend(value.size())?;
                nodes.extend(value.display().iter().cloned());
            }
            arguments.positional = vec![Value::content(nodes)];
        }
        match callee {
            Value::Function(function) => Ok(self.call(&function, arguments)?.display()),
            symbol => {
                let mut fields = BTreeMap::from([("accent".into(), symbol)]);
                if let Some(base) = arguments.positional.first() {
                    fields.insert("base".into(), Value::Content(base.display()));
                }
                Ok(Value::element("math.accent", fields).display())
            }
        }
    }

    fn flat_arguments(&mut self, node: &SyntaxNode, output: &mut Vec<Node>) -> Outcome<()> {
        let children: Vec<_> = node.children().collect();
        for child in &children {
            self.spend(1)?;
            match child.kind() {
                SyntaxKind::Space => {}
                SyntaxKind::Ident => {
                    let name = child.text().as_str();
                    if name.chars().count() == 1 {
                        output.push(Node::Text(name.into()));
                    } else {
                        let shown = self.math_variable(name)?.display();
                        output.extend(shown.iter().cloned());
                    }
                }
                SyntaxKind::Array | SyntaxKind::Named | SyntaxKind::Spread => {
                    self.deeper(|this| this.flat_arguments(child, output))?;
                }
                _ if child.cast::<Expr<'_>>().is_some() => {
                    let shown = self.math_node(child, Blanks::default())?;
                    self.spend(shown.len())?;
                    output.extend(shown.iter().cloned());
                }
                _ if !child.text().is_empty() => {
                    output.push(Node::Text(child.text().as_str().into()));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn math_arguments(&mut self, arguments: ast::Args<'_>) -> Outcome<Arguments> {
        let mut output = Arguments::default();
        let nodes: Vec<_> = arguments.to_untyped().children().collect();
        let is_blank =
            |node: Option<&&SyntaxNode>| node.is_some_and(|node| node.kind() == SyntaxKind::Space);
        let mut empty = false;
        for (index, node) in nodes.iter().enumerate() {
            self.spend(1)?;
            match node.kind() {
                SyntaxKind::Comma => {
                    if empty {
                        output.positional.push(Value::content(Vec::new()));
                    }
                    empty = true;
                    continue;
                }
                SyntaxKind::LeftParen => {
                    empty = nodes.len() > 2
                        && nodes
                            .get(index + 1..)
                            .unwrap_or_default()
                            .iter()
                            .any(|node| node.kind() == SyntaxKind::Comma);
                    continue;
                }
                _ => {}
            }
            let Some(argument) = node.cast::<ast::Arg<'_>>() else {
                continue;
            };
            if node.kind() == SyntaxKind::Space {
                continue;
            }
            empty = false;
            let blanks = Blanks {
                before: index > 0 && is_blank(nodes.get(index - 1)),
                after: is_blank(nodes.get(index + 1)),
            };
            match argument {
                ast::Arg::Pos(Expr::Array(row)) if row.to_untyped().kind() == SyntaxKind::Array => {
                    let mut cells = Vec::new();
                    for item in row.items() {
                        if let ast::ArrayItem::Pos(cell) = item {
                            cells.push(self.math_argument(cell, blanks)?);
                        }
                    }
                    output.positional.push(Value::array(cells));
                }
                ast::Arg::Pos(expression) => {
                    let value = self.math_argument(expression, blanks)?;
                    output.positional.push(value);
                }
                ast::Arg::Named(named) => {
                    let value = self.math_argument(named.expr(), Blanks::default())?;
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

    /// An argument: the value of code, or otherwise content.
    fn math_argument(&mut self, expression: Expr<'_>, blanks: Blanks) -> Outcome<Value> {
        let node = expression.to_untyped();
        let expression = match expression {
            Expr::Math(math) => {
                let mut parts = math
                    .to_untyped()
                    .children()
                    .filter(|child| !matches!(child.kind(), SyntaxKind::Space | SyntaxKind::Hash));
                match (parts.next().and_then(|part| part.cast()), parts.next()) {
                    (Some(only), None) if starts_with_hash(math.to_untyped()) => only,
                    _ => expression,
                }
            }
            other => other,
        };
        if is_code(expression) {
            return self.expression(expression);
        }
        self.math_node(node, blanks).map(Value::Content)
    }
}

fn starts_with_hash(node: &SyntaxNode) -> bool {
    node.children()
        .find(|child| child.kind() != SyntaxKind::Space)
        .is_some_and(|child| child.kind() == SyntaxKind::Hash)
}

/// Expressions that only code can produce.
fn is_code(expression: Expr<'_>) -> bool {
    match expression {
        Expr::Ident(_)
        | Expr::None(_)
        | Expr::Auto(_)
        | Expr::Bool(_)
        | Expr::Int(_)
        | Expr::Float(_)
        | Expr::Numeric(_)
        | Expr::Code(_)
        | Expr::Content(_)
        | Expr::Parenthesized(_)
        | Expr::Array(_)
        | Expr::Dict(_)
        | Expr::Closure(_) => true,
        Expr::FieldAccess(access) => !is_math_name(access.target()),
        Expr::FuncCall(call) => is_code_call(call),
        _ => false,
    }
}

fn is_math_name(expression: Expr<'_>) -> bool {
    let mut current = expression;
    loop {
        match current {
            Expr::MathIdent(_) => return true,
            Expr::FieldAccess(access) => current = access.target(),
            _ => return false,
        }
    }
}

fn is_code_call(call: ast::FuncCall<'_>) -> bool {
    !is_math_name(call.callee())
}

fn starts_with_parenthesis(node: &SyntaxNode) -> bool {
    match node.cast::<Expr<'_>>() {
        Some(Expr::MathDelimited(_)) => node
            .children()
            .next()
            .is_some_and(|open| source_text(open) == "("),
        // The parser marks parentheses that a fraction makes redundant.
        Some(Expr::MathFrac(fraction)) => fraction
            .num()
            .to_untyped()
            .children()
            .next()
            .is_some_and(|open| open.kind() == SyntaxKind::LeftParen),
        Some(Expr::MathAttach(attach)) => match attach.base() {
            base @ Expr::MathDelimited(_) => starts_with_parenthesis(base.to_untyped()),
            _ => false,
        },
        _ => false,
    }
}

/// Split a letter and the brackets after it when the reference converter does
/// not read them as a function and its argument.
fn separate_argument(numerator: Expr<'_>) -> Option<(&SyntaxNode, Expr<'_>)> {
    let Expr::Math(math) = numerator else {
        return None;
    };
    let mut children = math.to_untyped().children();
    let (name, argument) = (children.next()?, children.next()?);
    let single = match name.kind() {
        SyntaxKind::MathText => name.text().chars().count() == 1,
        kind => matches!(kind, SyntaxKind::MathShorthand | SyntaxKind::Str),
    };
    let argument = argument.cast::<Expr<'_>>()?;
    let applies = single && starts_with_parenthesis(argument.to_untyped());
    (!applies && children.next().is_none() && matches!(argument, Expr::MathDelimited(_)))
        .then_some((name, argument))
}

fn preceded_by_blank(parent: &SyntaxNode, child: Expr<'_>) -> bool {
    let children: Vec<_> = parent.children().collect();
    children
        .iter()
        .position(|node| std::ptr::eq(*node, child.to_untyped()))
        .and_then(|index| index.checked_sub(1))
        .and_then(|index| children.get(index))
        .is_some_and(|node| node.kind() == SyntaxKind::Space)
}
