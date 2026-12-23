//! Small, data-only implementation of Pandoc's standalone-template language.
//!
//! Templates are parsed as structured nodes before rendering. Variables are
//! never converted through a shell or evaluated as code; format adapters supply
//! escaping and decide which templates to make available.

use folio_core::model::{Block, Document, Inline, MetaValue};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_PARSE_DEPTH: usize = 128;
const MAX_RENDER_DEPTH: usize = 64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TemplateValue {
    Null,
    Bool(bool),
    String(String),
    /// A value supplied as metadata (`-M`): it is passed through the adapter's
    /// output escaper when interpolated. `-V` values remain ordinary strings.
    EscapedString(String),
    List(Vec<Self>),
    Map(BTreeMap<String, Self>),
}

impl TemplateValue {
    fn truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(value) => *value,
            Self::String(value) | Self::EscapedString(value) => !value.is_empty(),
            Self::List(values) => !values.is_empty(),
            Self::Map(values) => !values.is_empty(),
        }
    }

    fn as_text(&self, escape: &impl Fn(&str) -> String) -> String {
        match self {
            Self::Null => String::new(),
            // A map has no text of its own, but shows that it is there.
            Self::Map(_) => "true".into(),
            Self::Bool(value) => value.to_string(),
            Self::String(value) => value.clone(),
            Self::EscapedString(value) => escape(value),
            Self::List(values) => values
                .iter()
                .map(|value| value.as_text(escape))
                .collect::<Vec<_>>()
                .join(""),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TemplateContext {
    values: BTreeMap<String, TemplateValue>,
}

impl TemplateContext {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, name: impl Into<String>, value: TemplateValue) {
        self.values.insert(name.into(), value);
    }

    pub fn insert_variable(&mut self, name: impl Into<String>, value: impl Into<String>) {
        insert_path(
            &mut self.values,
            &name.into(),
            TemplateValue::String(value.into()),
        );
    }

    pub fn insert_metadata(&mut self, name: impl Into<String>, value: TemplateValue) {
        insert_path(&mut self.values, &name.into(), escape_strings(value));
    }

    pub fn value(&self, name: &str) -> Option<&TemplateValue> {
        let mut parts = name.split('.');
        let mut value = self.values.get(parts.next()?)?;
        for part in parts {
            value = match value {
                TemplateValue::Map(values) => values.get(part)?,
                _ => return None,
            };
        }
        Some(value)
    }

    /// Build the writer-visible context in deterministic precedence order:
    /// document metadata, `-M` metadata overrides, `-V` variables, then
    /// generated body/include values and the explicitly selected language.
    pub fn from_document(
        document: &Document,
        body: &str,
        before_body: &str,
        after_body: &str,
        metadata_overrides: &[(String, MetaValue)],
        variables: &[(String, String)],
        language: Option<&str>,
    ) -> Self {
        let mut context = Self::new();
        for (key, value) in &document.metadata {
            context.insert(key.clone(), metadata_value(value));
        }
        for (key, value) in metadata_overrides {
            context.insert_metadata(key.clone(), metadata_value(value));
        }
        for (key, value) in variables {
            context.insert_variable(key.clone(), value.clone());
        }
        context.insert("body", TemplateValue::String(body.to_owned()));
        context.insert(
            "include-before",
            TemplateValue::String(before_body.to_owned()),
        );
        context.insert(
            "include-after",
            TemplateValue::String(after_body.to_owned()),
        );
        context.insert("before-body", TemplateValue::String(before_body.to_owned()));
        context.insert("after-body", TemplateValue::String(after_body.to_owned()));
        if let Some(language) = language {
            context.insert_variable("lang", language);
        } else if context.value("lang").is_none() {
            context.insert_variable("lang", "en-US");
        }
        context
    }
}

fn insert_path(root: &mut BTreeMap<String, TemplateValue>, path: &str, value: TemplateValue) {
    let mut parts = path.split('.').peekable();
    let Some(first) = parts.next() else { return };
    let mut map = root;
    let mut current = first;
    for next in parts {
        let entry = map
            .entry(current.to_owned())
            .or_insert_with(|| TemplateValue::Map(BTreeMap::new()));
        if !matches!(entry, TemplateValue::Map(_)) {
            *entry = TemplateValue::Map(BTreeMap::new());
        }
        let TemplateValue::Map(children) = entry else {
            unreachable!()
        };
        map = children;
        current = next;
    }
    map.insert(current.to_owned(), value);
}

fn lookup_path<'a>(value: &'a TemplateValue, path: &str) -> Option<&'a TemplateValue> {
    let mut current = value;
    for part in path.split('.') {
        current = match current {
            TemplateValue::Map(map) => map.get(part)?,
            _ => return None,
        };
    }
    Some(current)
}

fn sanitize_template_value(value: &mut TemplateValue) {
    match value {
        TemplateValue::String(text) | TemplateValue::EscapedString(text) => {
            *text = crate::writer::sanitize_terminal_text(text);
        }
        TemplateValue::List(values) => values.iter_mut().for_each(sanitize_template_value),
        TemplateValue::Map(values) => values.values_mut().for_each(sanitize_template_value),
        TemplateValue::Null | TemplateValue::Bool(_) => {}
    }
}

fn escape_strings(value: TemplateValue) -> TemplateValue {
    match value {
        TemplateValue::String(value) | TemplateValue::EscapedString(value) => {
            TemplateValue::EscapedString(value)
        }
        TemplateValue::List(values) => {
            TemplateValue::List(values.into_iter().map(escape_strings).collect())
        }
        TemplateValue::Map(values) => TemplateValue::Map(
            values
                .into_iter()
                .map(|(key, value)| (key, escape_strings(value)))
                .collect(),
        ),
        other => other,
    }
}

fn metadata_titleblock(
    document: &Document,
    overrides: &[(String, MetaValue)],
    escape: &impl Fn(&str) -> String,
) -> Option<String> {
    let value_for = |key: &str| {
        overrides
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, value)| metadata_value(value))
            .or_else(|| document.metadata.get(key).map(metadata_value))
            .filter(|value| {
                matches!(
                    value,
                    TemplateValue::String(_)
                        | TemplateValue::EscapedString(_)
                        | TemplateValue::List(_)
                )
            })
    };
    let mut lines = Vec::new();
    if let Some(title) = value_for("title") {
        let title = title.as_text(escape);
        if !title.is_empty() {
            lines.push(title);
        }
    }
    if let Some(author) = value_for("author") {
        let authors = match author {
            TemplateValue::List(values) => values
                .iter()
                .map(|value| value.as_text(escape))
                .filter(|value| !value.is_empty())
                .collect::<Vec<_>>()
                .join("; "),
            value => value.as_text(escape),
        };
        if !authors.is_empty() {
            lines.push(authors);
        }
    }
    if let Some(date) = value_for("date") {
        let date = date.as_text(escape);
        if !date.is_empty() {
            lines.push(date);
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn escape_metadata_value(value: &MetaValue, escape: &impl Fn(&str) -> String) -> MetaValue {
    match value {
        MetaValue::Map(values) => MetaValue::Map(
            values
                .iter()
                .map(|(key, value)| (key.clone(), escape_metadata_value(value, escape)))
                .collect(),
        ),
        MetaValue::List(values) => MetaValue::List(
            values
                .iter()
                .map(|value| escape_metadata_value(value, escape))
                .collect(),
        ),
        MetaValue::Bool(value) => MetaValue::Bool(*value),
        MetaValue::String(value) => MetaValue::String(escape(value)),
        MetaValue::Inlines(inlines) => MetaValue::String(escape(&inlines_text(inlines))),
        MetaValue::Blocks(blocks) => MetaValue::String(escape(&blocks_text(blocks))),
    }
}

fn metadata_value(value: &MetaValue) -> TemplateValue {
    match value {
        MetaValue::Map(values) => TemplateValue::Map(
            values
                .iter()
                .map(|(key, value)| (key.clone(), metadata_value(value)))
                .collect(),
        ),
        MetaValue::List(values) => TemplateValue::List(values.iter().map(metadata_value).collect()),
        MetaValue::Bool(value) => TemplateValue::Bool(*value),
        MetaValue::String(value) => TemplateValue::String(value.clone()),
        MetaValue::Inlines(inlines) => TemplateValue::String(inlines_text(inlines)),
        MetaValue::Blocks(blocks) => TemplateValue::String(blocks_text(blocks)),
    }
}

fn inlines_text(inlines: &[Inline]) -> String {
    let mut output = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                output.push_str(text)
            }
            Inline::Space | Inline::SoftBreak => output.push(' '),
            Inline::LineBreak => output.push('\n'),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => output.push_str(&inlines_text(children)),
            Inline::RawInline(_, text) => output.push_str(text),
            Inline::Note(_) => {}
        }
    }
    output
}

fn blocks_text(blocks: &[Block]) -> String {
    let mut output = String::new();
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            output.push('\n');
        }
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                output.push_str(&inlines_text(inlines));
            }
            Block::LineBlock(lines) => {
                output.push_str(
                    &lines
                        .iter()
                        .map(|line| inlines_text(line))
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            Block::CodeBlock(_, text) | Block::RawBlock(_, text) => output.push_str(text),
            Block::BlockQuote(inner) | Block::Div(_, inner) => output.push_str(&blocks_text(inner)),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                output.push_str(
                    &items
                        .iter()
                        .map(|item| blocks_text(item))
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    output.push_str(&inlines_text(term));
                    for definition in definitions {
                        output.push('\n');
                        output.push_str(&blocks_text(definition));
                    }
                }
            }
            Block::HorizontalRule | Block::Table(_) | Block::Figure(_, _, _) => {}
        }
    }
    output
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TemplateError {
    pub message: String,
}

impl TemplateError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for TemplateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}
impl std::error::Error for TemplateError {}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Text(String),
    Variable(String, String),
    If(Vec<(String, Vec<Node>)>, Vec<Node>),
    For(String, Vec<Node>, Vec<Node>),
    Partial(String, Option<String>),
    Indent,
}

fn partial_names(nodes: &[Node]) -> Vec<String> {
    let mut names = Vec::new();
    for node in nodes {
        match node {
            Node::Partial(name, _) => names.push(name.clone()),
            Node::If(branches, fallback) => {
                for (_, branch) in branches {
                    names.extend(partial_names(branch));
                }
                names.extend(partial_names(fallback));
            }
            Node::For(_, body, separator) => {
                names.extend(partial_names(body));
                names.extend(partial_names(separator));
            }
            Node::Text(_) | Node::Variable(_, _) | Node::Indent => {}
        }
    }
    names
}

#[derive(Clone, Debug)]
pub struct TemplateEngine {
    partials: BTreeMap<String, String>,
    max_render_depth: usize,
}

impl Default for TemplateEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TemplateEngine {
    pub fn new() -> Self {
        Self {
            partials: BTreeMap::new(),
            max_render_depth: MAX_RENDER_DEPTH,
        }
    }

    pub fn with_max_render_depth(mut self, depth: usize) -> Self {
        self.max_render_depth = depth.max(1);
        self
    }

    pub fn add_partial(&mut self, name: impl Into<String>, source: impl Into<String>) {
        self.partials.insert(name.into(), source.into());
    }

    /// Render a template with a writer-specific escape function. Ordinary
    /// document metadata and `-V` values are inserted verbatim; strings
    /// supplied through `-M` are escaped through `escape`.
    pub fn render(
        &self,
        source: &str,
        context: &TemplateContext,
        escape: impl Fn(&str) -> String,
    ) -> Result<String, TemplateError> {
        let mut cursor = 0;
        let (nodes, stop) = parse_nodes(source, &mut cursor, &[], 0)?;
        if stop.is_some() {
            return Err(TemplateError::new("unexpected template directive"));
        }
        let root = TemplateValue::Map(context.values.clone());
        let mut scopes = vec![root];
        let mut output = String::new();
        self.render_nodes(&nodes, &mut scopes, &escape, 0, &mut output)?;
        Ok(output)
    }

    fn render_nodes(
        &self,
        nodes: &[Node],
        scopes: &mut Vec<TemplateValue>,
        escape: &impl Fn(&str) -> String,
        depth: usize,
        output: &mut String,
    ) -> Result<(), TemplateError> {
        if depth > self.max_render_depth {
            return Err(TemplateError::new(
                "template rendering recursion limit exceeded",
            ));
        }
        let mut indent_next = false;
        for node in nodes {
            match node {
                Node::Text(text) => output.push_str(text),
                Node::Indent => indent_next = true,
                Node::Variable(expression, separator) => {
                    let (name, joiner) = variable_name_and_separator(expression, separator);
                    let mut rendered = String::new();
                    if let Some(value) = lookup_scopes(scopes, name) {
                        if let TemplateValue::List(values) = value {
                            for (index, value) in values.iter().enumerate() {
                                if index > 0 {
                                    rendered.push_str(joiner);
                                }
                                rendered.push_str(&value.as_text(escape));
                            }
                        } else {
                            rendered.push_str(&value.as_text(escape));
                        }
                    }
                    if indent_next {
                        let indentation = output
                            .rsplit('\n')
                            .next()
                            .unwrap_or_default()
                            .chars()
                            .count();
                        output.push_str(&indent_multiline(&rendered, indentation));
                        indent_next = false;
                    } else {
                        output.push_str(&rendered);
                    }
                }
                Node::If(branches, fallback) => {
                    let selected = branches
                        .iter()
                        .find(|(name, _)| {
                            lookup_scopes(scopes, name).is_some_and(TemplateValue::truthy)
                        })
                        .map(|(_, nodes)| nodes)
                        .unwrap_or(fallback);
                    self.render_nodes(selected, scopes, escape, depth, output)?;
                }
                Node::For(name, body, separator) => {
                    let Some(value) = lookup_scopes(scopes, name).cloned() else {
                        continue;
                    };
                    let values = iterable_values(value);
                    for (index, value) in values.into_iter().enumerate() {
                        if index > 0 {
                            self.render_nodes(separator, scopes, escape, depth, output)?;
                        }
                        let mut frame = BTreeMap::new();
                        frame.insert("it".to_owned(), value.clone());
                        frame.insert(name.clone(), value);
                        scopes.push(TemplateValue::Map(frame));
                        let rendered = self.render_nodes(body, scopes, escape, depth + 1, output);
                        scopes.pop();
                        rendered?;
                    }
                }
                Node::Partial(name, each) => {
                    let Some(source) = self.partials.get(name) else {
                        return Err(TemplateError::new(format!(
                            "template partial {name:?} not found"
                        )));
                    };
                    if let Some(each_name) = each {
                        let Some(value) = lookup_scopes(scopes, each_name).cloned() else {
                            continue;
                        };
                        for value in iterable_values(value) {
                            let mut frame = BTreeMap::new();
                            frame.insert("it".to_owned(), value.clone());
                            frame.insert(each_name.clone(), value);
                            scopes.push(TemplateValue::Map(frame));
                            let rendered =
                                self.render_partial(source, scopes, escape, depth + 1, output);
                            scopes.pop();
                            rendered?;
                        }
                    } else {
                        self.render_partial(source, scopes, escape, depth + 1, output)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn render_partial(
        &self,
        source: &str,
        scopes: &mut Vec<TemplateValue>,
        escape: &impl Fn(&str) -> String,
        depth: usize,
        output: &mut String,
    ) -> Result<(), TemplateError> {
        let mut cursor = 0;
        let (nodes, stop) = parse_nodes(source, &mut cursor, &[], 0)?;
        if stop.is_some() {
            return Err(TemplateError::new(
                "unexpected directive in template partial",
            ));
        }
        self.render_nodes(&nodes, scopes, escape, depth, output)
    }
}

fn variable_name_and_separator<'a>(expression: &'a str, default: &'a str) -> (&'a str, &'a str) {
    // Values are never wrapped here, so asking for that changes nothing.
    let expression = expression.strip_suffix("/nowrap").unwrap_or(expression);
    if let Some(open) = expression.find('[')
        && expression.ends_with(']')
    {
        return (
            &expression[..open],
            &expression[open + 1..expression.len() - 1],
        );
    }
    (expression, default)
}

fn indent_multiline(value: &str, indentation: usize) -> String {
    if !value.contains('\n') || indentation == 0 {
        return value.to_owned();
    }
    let prefix = " ".repeat(indentation);
    let mut output =
        String::with_capacity(value.len() + prefix.len() * value.matches('\n').count());
    for (index, line) in value.split('\n').enumerate() {
        if index > 0 {
            output.push('\n');
            if !line.is_empty() {
                output.push_str(&prefix);
            }
        }
        output.push_str(line);
    }
    output
}

fn iterable_values(value: TemplateValue) -> Vec<TemplateValue> {
    match value {
        TemplateValue::List(values) => values,
        TemplateValue::Map(values) => values.into_values().collect(),
        TemplateValue::Null => Vec::new(),
        other => vec![other],
    }
}

fn lookup_scopes<'a>(scopes: &'a [TemplateValue], expression: &str) -> Option<&'a TemplateValue> {
    for frame in scopes.iter().rev() {
        if let Some(value) = lookup_path(frame, expression) {
            return Some(value);
        }
    }
    None
}

fn parse_nodes(
    source: &str,
    cursor: &mut usize,
    terminators: &[&str],
    depth: usize,
) -> Result<(Vec<Node>, Option<String>), TemplateError> {
    if depth > MAX_PARSE_DEPTH {
        return Err(TemplateError::new("template nesting limit exceeded"));
    }
    let mut nodes = Vec::new();
    while *cursor < source.len() {
        let Some(relative) = source[*cursor..].find('$') else {
            nodes.push(Node::Text(source[*cursor..].to_owned()));
            *cursor = source.len();
            break;
        };
        let dollar = *cursor + relative;
        if dollar > *cursor {
            nodes.push(Node::Text(source[*cursor..dollar].to_owned()));
        }
        if source[dollar..].starts_with("$--") {
            let comment_start = dollar + 3;
            let Some(relative_end) = source[comment_start..].find("--$") else {
                return Err(TemplateError::new("unterminated template comment"));
            };
            *cursor = comment_start + relative_end + 3;
            continue;
        }
        if source[dollar..].starts_with("$$") {
            nodes.push(Node::Text("$".to_owned()));
            *cursor = dollar + 2;
            continue;
        }
        let (token, next_cursor) = if source[dollar..].starts_with("${") {
            let tail = &source[dollar + 2..];
            let Some(end) = tail.find('}') else {
                return Err(TemplateError::new("unterminated ${...} template variable"));
            };
            (&tail[..end], dollar + 2 + end + 1)
        } else {
            let tail = &source[dollar + 1..];
            let Some(end) = tail.find('$') else {
                nodes.push(Node::Text(source[dollar..].to_owned()));
                *cursor = source.len();
                break;
            };
            (&tail[..end], dollar + 1 + end + 1)
        };
        *cursor = next_cursor;
        if terminators.iter().any(|terminator| {
            token == *terminator || (*terminator == "elseif" && token.starts_with("elseif("))
        }) {
            return Ok((nodes, Some(token.to_owned())));
        }
        if let Some(condition) = directive_argument(token, "if") {
            let mut branches = vec![(condition.to_owned(), Vec::new())];
            let mut branch_index = 0;
            let mut fallback = Vec::new();
            loop {
                let (body, stop) =
                    parse_nodes(source, cursor, &["elseif", "else", "endif"], depth + 1)?;
                branches[branch_index].1 = body;
                match stop.as_deref() {
                    Some(stop) if stop.starts_with("elseif(") => {
                        let condition = directive_argument(stop, "elseif")
                            .ok_or_else(|| TemplateError::new("invalid elseif directive"))?;
                        branches.push((condition.to_owned(), Vec::new()));
                        branch_index += 1;
                    }
                    Some("else") => {
                        let (body, end) = parse_nodes(source, cursor, &["endif"], depth + 1)?;
                        fallback = body;
                        if end.as_deref() != Some("endif") {
                            return Err(TemplateError::new("if directive is missing $endif$"));
                        }
                        break;
                    }
                    Some("endif") => break,
                    _ => return Err(TemplateError::new("if directive is missing $endif$")),
                }
            }
            nodes.push(Node::If(branches, fallback));
            continue;
        }
        if let Some(variable) = directive_argument(token, "for") {
            let (body, stop) = parse_nodes(source, cursor, &["sep", "endfor"], depth + 1)?;
            let separator = if stop.as_deref() == Some("sep") {
                let (separator, end) = parse_nodes(source, cursor, &["endfor"], depth + 1)?;
                if end.as_deref() != Some("endfor") {
                    return Err(TemplateError::new("for directive is missing $endfor$"));
                }
                separator
            } else if stop.as_deref() == Some("endfor") {
                Vec::new()
            } else {
                return Err(TemplateError::new("for directive is missing $endfor$"));
            };
            nodes.push(Node::For(variable.to_owned(), body, separator));
            continue;
        }
        if let Some((each, partial)) = token.split_once(':')
            && let Some(partial_name) = partial.strip_suffix("()")
        {
            nodes.push(Node::Partial(
                partial_name.trim_matches(['"', '\'']).to_owned(),
                Some(each.to_owned()),
            ));
            continue;
        }
        if let Some(partial) = token.strip_suffix("()") {
            nodes.push(Node::Partial(
                partial.trim_matches(['"', '\'']).to_owned(),
                None,
            ));
            continue;
        }
        if token == "^" {
            nodes.push(Node::Indent);
            continue;
        }
        if token.starts_with("elseif(")
            || token == "else"
            || token == "endif"
            || token == "sep"
            || token == "endfor"
        {
            return Err(TemplateError::new(format!(
                "unexpected template directive ${token}$"
            )));
        }
        nodes.push(Node::Variable(token.to_owned(), String::new()));
    }
    Ok((nodes, None))
}

fn directive_argument<'a>(token: &'a str, directive: &str) -> Option<&'a str> {
    token
        .strip_prefix(directive)?
        .strip_prefix('(')?
        .strip_suffix(')')
}

#[derive(Clone, Debug, Default)]
pub struct TemplateResolver {
    user_data_dir: Option<PathBuf>,
    data_dirs: Vec<PathBuf>,
    bundled: BTreeMap<String, String>,
}

impl TemplateResolver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn user_data_dir(mut self, path: impl Into<PathBuf>) -> Self {
        self.user_data_dir = Some(path.into());
        self
    }

    pub fn add_data_dir(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        if path.is_absolute() {
            self.data_dirs.push(path);
        }
    }

    pub fn add_bundled(&mut self, name: impl Into<String>, source: impl Into<String>) {
        self.bundled.insert(name.into(), source.into());
    }

    /// Create an engine and load every partial referenced by the template,
    /// including transitive partials. A visited set bounds cyclic include graphs;
    /// rendering still enforces its separate recursion limit.
    pub fn engine_for(
        &self,
        template_source: &str,
        writer_ext: &str,
    ) -> Result<TemplateEngine, TemplateError> {
        let mut cursor = 0;
        let (nodes, stop) = parse_nodes(template_source, &mut cursor, &[], 0)?;
        if stop.is_some() {
            return Err(TemplateError::new("unexpected directive in template"));
        }
        let mut engine = TemplateEngine::new();
        let mut loaded = BTreeSet::new();
        let mut pending = partial_names(&nodes);
        while let Some(name) = pending.pop() {
            if !loaded.insert(name.clone()) {
                continue;
            }
            let source = self.resolve(Some(Path::new(&name)), "", writer_ext)?;
            let mut cursor = 0;
            let (nodes, stop) = parse_nodes(&source, &mut cursor, &[], 0)?;
            if stop.is_some() {
                return Err(TemplateError::new(format!(
                    "unexpected directive in template partial {name:?}"
                )));
            }
            pending.extend(partial_names(&nodes));
            engine.add_partial(name, source);
        }
        Ok(engine)
    }

    /// Resolve an explicit template first, then user and configured data dirs,
    /// then a bundled fallback. Extensionless names retry with `writer_ext`.
    pub fn resolve(
        &self,
        explicit: Option<&Path>,
        default_name: &str,
        writer_ext: &str,
    ) -> Result<String, TemplateError> {
        let requested = explicit.unwrap_or_else(|| Path::new(default_name));
        if requested.is_file() {
            return fs::read_to_string(requested).map_err(|error| {
                TemplateError::new(format!(
                    "cannot read template {}: {error}",
                    requested.display()
                ))
            });
        }
        let mut candidates = Vec::new();
        if let Some(directory) = &self.user_data_dir {
            candidates.push(directory.clone());
        }
        candidates.extend(self.data_dirs.iter().cloned());
        for directory in candidates {
            for name in template_names(requested, writer_ext) {
                let path = directory.join("templates").join(&name);
                if path.is_file() {
                    return fs::read_to_string(&path).map_err(|error| {
                        TemplateError::new(format!(
                            "cannot read template {}: {error}",
                            path.display()
                        ))
                    });
                }
            }
        }
        for name in template_names(requested, writer_ext) {
            if let Some(source) = self.bundled.get(&name) {
                return Ok(source.clone());
            }
        }
        Err(TemplateError::new(format!(
            "template {:?} not found in the requested path, data directories, or bundled defaults",
            requested
        )))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TemplateOptions {
    pub template: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub metadata: Vec<(String, MetaValue)>,
    pub variables: Vec<(String, String)>,
    pub before_body: Vec<PathBuf>,
    pub after_body: Vec<PathBuf>,
    pub language: Option<String>,
}

impl TemplateOptions {
    pub fn render(
        &self,
        document: &Document,
        body: &str,
        format: &str,
        standalone: bool,
        escape: impl Fn(&str) -> String,
    ) -> Result<String, TemplateError> {
        let template_mode = standalone
            || self.template.is_some()
            || !self.before_body.is_empty()
            || !self.after_body.is_empty();
        if !template_mode {
            return Ok(body.to_owned());
        }
        let mut before = read_includes(&self.before_body)?;
        let mut after = read_includes(&self.after_body)?;
        if matches!(format, "asciidoc" | "asciidoc_legacy" | "asciidoctor") {
            let trim_line_endings = |text: &mut String| {
                let trimmed = text.trim_end_matches(['\r', '\n']).len();
                text.truncate(trimmed);
            };
            trim_line_endings(&mut before);
            trim_line_endings(&mut after);
        }
        let mut resolver = TemplateResolver::new();
        if let Some(data_dir) = &self.data_dir {
            resolver = resolver.user_data_dir(data_dir);
        }
        if let Some(data_dirs) = std::env::var_os("PANDOC_DATA_DIRS") {
            for directory in std::env::split_paths(&data_dirs) {
                resolver.add_data_dir(directory);
            }
        }
        let fallback = match format {
            "plain" => include_str!("../templates/plain.template"),
            "man" => include_str!("../templates/man.template"),
            "texinfo" => include_str!("../templates/texinfo.template"),
            "context" => include_str!("../templates/context.template"),
            "haddock" => include_str!("../templates/haddock.template"),
            "asciidoc" | "asciidoc_legacy" | "asciidoctor" => {
                include_str!("../templates/asciidoc.template")
            }
            _ if self.template.is_some() => "$body$",
            _ => {
                return Err(TemplateError::new(format!(
                    "standalone output for {format:?} requires an explicit template"
                )));
            }
        };
        resolver.add_bundled(format, fallback);
        let source = resolver.resolve(self.template.as_deref(), format, "template")?;
        let engine = resolver.engine_for(&source, "template")?;
        let template_body = if matches!(format, "plain" | "ansi")
            && !body.is_empty()
            && body.ends_with('\n')
            && !body.ends_with("\n\n")
        {
            format!("{body}\n")
        } else {
            body.to_owned()
        };
        let mut context_document = document.clone();
        if matches!(format, "asciidoc" | "asciidoc_legacy" | "asciidoctor") {
            for value in context_document.metadata.values_mut() {
                *value = escape_metadata_value(value, &escape);
            }
        }
        let mut context = TemplateContext::from_document(
            &context_document,
            &template_body,
            &before,
            &after,
            &self.metadata,
            &self.variables,
            self.language.as_deref(),
        );
        context.insert("is-standalone", TemplateValue::Bool(standalone));
        if context.value("titleblock").is_none()
            && let Some(titleblock) = metadata_titleblock(document, &self.metadata, &escape)
        {
            context.insert("titleblock", TemplateValue::String(titleblock));
        }
        if matches!(format, "plain" | "ansi") {
            for (name, value) in &mut context.values {
                if name != "body" {
                    sanitize_template_value(value);
                }
            }
        }
        let mut rendered = engine.render(&source, &context, escape)?;
        if matches!(format, "plain" | "ansi") {
            let trailing_newlines = rendered.chars().rev().take_while(|ch| *ch == '\n').count();
            if trailing_newlines > 1 {
                rendered.truncate(rendered.len() - trailing_newlines + 1);
            }
        }
        Ok(rendered)
    }
}

fn read_includes(paths: &[PathBuf]) -> Result<String, TemplateError> {
    paths
        .iter()
        .map(|path| {
            fs::read_to_string(path).map_err(|error| {
                TemplateError::new(format!("cannot read include {}: {error}", path.display()))
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|contents| contents.concat())
}

fn template_names(requested: &Path, writer_ext: &str) -> Vec<String> {
    let base = requested
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let mut names = vec![base.to_owned()];
    if requested.extension().is_none() && !writer_ext.is_empty() {
        names.push(format!("{base}.{writer_ext}"));
    }
    names
}
