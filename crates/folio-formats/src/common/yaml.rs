//! The YAML subset used by CommonMark-family metadata blocks.
//!
//! Supports block mappings and sequences, flow collections, plain/quoted scalars
//! and literal/folded block scalars. Anchors, aliases and tags are rejected rather
//! than silently misread.

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Yaml {
    Null,
    Bool(bool),
    /// Any string scalar; Pandoc parses these as Markdown.
    Text(String),
    Sequence(Vec<Yaml>),
    Mapping(Vec<(String, Yaml)>),
}

#[derive(Clone, Copy)]
struct Line<'a> {
    indent: usize,
    text: &'a str,
}

pub(super) fn parse_document(source: &str) -> Result<Yaml, String> {
    let lines: Vec<Line> = source
        .lines()
        .map(|line| {
            let text = line.trim_start_matches(' ');
            Line {
                indent: line.len() - text.len(),
                text: text.trim_end(),
            }
        })
        .collect();
    let mut parser = BlockParser { lines, index: 0 };
    parser.skip_ignorable();
    if parser.index >= parser.lines.len() {
        return Ok(Yaml::Mapping(Vec::new()));
    }
    let indent = parser.lines[parser.index].indent;
    let value = parser.block(indent)?;
    parser.skip_ignorable();
    if parser.index < parser.lines.len() {
        return Err(format!("unexpected content at line {}", parser.index + 1));
    }
    Ok(value)
}

struct BlockParser<'a> {
    lines: Vec<Line<'a>>,
    index: usize,
}

fn is_ignorable(line: &Line) -> bool {
    line.text.is_empty() || line.text.starts_with('#')
}

fn sequence_item(text: &str) -> Option<&str> {
    if text == "-" {
        Some("")
    } else {
        text.strip_prefix("- ").or_else(|| text.strip_prefix("-\t"))
    }
}

/// Split `key: value`, honoring quoted keys; returns the key and the value text.
fn mapping_entry(text: &str) -> Result<Option<(String, &str)>, String> {
    if text.starts_with(['"', '\'']) {
        let (key, consumed) = quoted_scalar(text)?;
        let rest = text[consumed..].trim_start();
        return Ok(rest
            .strip_prefix(':')
            .filter(|value| value.is_empty() || value.starts_with([' ', '\t']))
            .map(|value| (key, value.trim())));
    }
    if text.starts_with(['[', '{']) {
        return Ok(None);
    }
    let bytes = text.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b':' && matches!(bytes.get(index + 1), None | Some(b' ' | b'\t')) {
            let key = text[..index].trim_end();
            if key.is_empty() {
                return Ok(None);
            }
            return Ok(Some((key.to_owned(), text[index + 1..].trim())));
        }
        if *byte == b'#' && index > 0 && matches!(bytes[index - 1], b' ' | b'\t') {
            return Ok(None);
        }
    }
    Ok(None)
}

impl<'a> BlockParser<'a> {
    fn skip_ignorable(&mut self) {
        while self.index < self.lines.len() && is_ignorable(&self.lines[self.index]) {
            self.index += 1;
        }
    }

    fn block(&mut self, indent: usize) -> Result<Yaml, String> {
        self.skip_ignorable();
        let Some(line) = self.lines.get(self.index).copied() else {
            return Ok(Yaml::Null);
        };
        if sequence_item(line.text).is_some() {
            self.sequence(indent)
        } else if mapping_entry(line.text)?.is_some() {
            self.mapping(indent)
        } else {
            self.index += 1;
            let first = line.text;
            self.scalar_with_continuation(first, indent.saturating_sub(1))
        }
    }

    fn mapping(&mut self, indent: usize) -> Result<Yaml, String> {
        let mut entries: Vec<(String, Yaml)> = Vec::new();
        loop {
            self.skip_ignorable();
            let Some(line) = self.lines.get(self.index).copied() else {
                break;
            };
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return Err(format!(
                    "bad indentation of a mapping entry at line {}",
                    self.index + 1
                ));
            }
            let Some((key, value)) = mapping_entry(line.text)? else {
                return Err(format!(
                    "could not find expected ':' at line {}",
                    self.index + 1
                ));
            };
            self.index += 1;
            let value = self.value(value, indent)?;
            entries.retain(|(existing, _)| *existing != key);
            entries.push((key, value));
        }
        Ok(Yaml::Mapping(entries))
    }

    fn sequence(&mut self, indent: usize) -> Result<Yaml, String> {
        let mut items = Vec::new();
        loop {
            self.skip_ignorable();
            let Some(line) = self.lines.get(self.index).copied() else {
                break;
            };
            if line.indent != indent {
                if line.indent > indent {
                    return Err(format!(
                        "bad indentation of a sequence entry at line {}",
                        self.index + 1
                    ));
                }
                break;
            }
            let Some(rest) = sequence_item(line.text) else {
                break;
            };
            if rest.is_empty() {
                self.index += 1;
                self.skip_ignorable();
                match self.lines.get(self.index) {
                    Some(next) if next.indent > indent => {
                        let nested = next.indent;
                        items.push(self.block(nested)?);
                    }
                    _ => items.push(Yaml::Null),
                }
                continue;
            }
            let offset = line.text.len() - rest.len();
            let item_indent = indent + offset;
            let item_text = rest.trim_start();
            let item_indent = item_indent + (rest.len() - item_text.len());
            if sequence_item(item_text).is_some() || mapping_entry(item_text)?.is_some() {
                self.lines[self.index] = Line {
                    indent: item_indent,
                    text: item_text,
                };
                items.push(self.block(item_indent)?);
            } else {
                self.index += 1;
                items.push(self.value(item_text, indent)?);
            }
        }
        Ok(Yaml::Sequence(items))
    }

    /// Parse the value text after `key:` or `- `; `parent` is the owning indentation.
    fn value(&mut self, text: &str, parent: usize) -> Result<Yaml, String> {
        if text.is_empty() || text.starts_with('#') {
            self.skip_ignorable();
            return match self.lines.get(self.index).copied() {
                Some(next) if next.indent > parent => self.block(next.indent),
                Some(next) if next.indent == parent && sequence_item(next.text).is_some() => {
                    self.sequence(parent)
                }
                _ => Ok(Yaml::Null),
            };
        }
        if text.starts_with(['&', '*', '!']) {
            return Err("anchors, aliases and tags are not supported in metadata".into());
        }
        if text.starts_with(['|', '>']) {
            return self.block_scalar(text, parent);
        }
        if text.starts_with(['[', '{']) {
            let mut source = text.to_owned();
            loop {
                match flow_value(&source) {
                    Ok(value) => return Ok(value),
                    Err(FlowError::Unterminated(kind)) => {
                        let Some(next) = self
                            .lines
                            .get(self.index)
                            .filter(|next| next.indent > parent)
                        else {
                            return Err(format!("unterminated flow {kind}"));
                        };
                        source.push(' ');
                        source.push_str(next.text);
                        self.index += 1;
                    }
                    Err(FlowError::Invalid(message)) => return Err(message),
                }
            }
        }
        self.scalar_with_continuation(text, parent)
    }

    fn scalar_with_continuation(&mut self, first: &str, parent: usize) -> Result<Yaml, String> {
        if first.starts_with(['"', '\'']) {
            let mut source = first.to_owned();
            loop {
                match quoted_scalar(&source) {
                    Ok((value, consumed)) => {
                        let rest = source[consumed..].trim();
                        if !rest.is_empty() && !rest.starts_with('#') {
                            return Err("unexpected text after a quoted scalar".into());
                        }
                        return Ok(Yaml::Text(value));
                    }
                    Err(_) if self.index < self.lines.len() => {
                        source.push('\n');
                        source.push_str(self.lines[self.index].text);
                        self.index += 1;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        let mut text = strip_comment(first).to_owned();
        let mut pending_newlines = 0;
        while let Some(next) = self.lines.get(self.index).copied() {
            if next.text.is_empty() {
                pending_newlines += 1;
                self.index += 1;
                continue;
            }
            if next.indent <= parent || next.text.starts_with('#') {
                break;
            }
            if mapping_entry(next.text)?.is_some() {
                return Err(format!(
                    "mapping values are not allowed in this context at line {}",
                    self.index + 1
                ));
            }
            if pending_newlines > 0 {
                text.push_str(&"\n".repeat(pending_newlines));
            } else {
                text.push(' ');
            }
            pending_newlines = 0;
            text.push_str(strip_comment(next.text));
            self.index += 1;
        }
        Ok(resolve_plain(&text))
    }

    fn block_scalar(&mut self, header: &str, parent: usize) -> Result<Yaml, String> {
        let folded = header.starts_with('>');
        let indicators = strip_comment(&header[1..]).trim();
        let chomp = if indicators.contains('-') {
            '-'
        } else if indicators.contains('+') {
            '+'
        } else {
            ' '
        };
        let mut body: Vec<&str> = Vec::new();
        let mut content_indent = None;
        let mut raw_lines = Vec::new();
        while let Some(line) = self.lines.get(self.index).copied() {
            if line.text.is_empty() {
                raw_lines.push(None);
                self.index += 1;
                continue;
            }
            if line.indent <= parent {
                break;
            }
            let indent = *content_indent.get_or_insert(line.indent);
            if line.indent < indent {
                break;
            }
            raw_lines.push(Some((line.indent - indent, line.text)));
            self.index += 1;
        }
        let mut trailing_blank = 0;
        while raw_lines.last().is_some_and(Option::is_none) {
            raw_lines.pop();
            trailing_blank += 1;
        }
        let rendered: Vec<String> = raw_lines
            .iter()
            .map(|line| match line {
                Some((extra, text)) => format!("{}{}", " ".repeat(*extra), text),
                None => String::new(),
            })
            .collect();
        body.extend(rendered.iter().map(String::as_str));
        let mut text = if folded {
            fold_lines(&body)
        } else {
            body.join("\n")
        };
        if !body.is_empty() {
            match chomp {
                '-' => {}
                '+' => {
                    text.push('\n');
                    text.push_str(&"\n".repeat(trailing_blank));
                }
                _ => text.push('\n'),
            }
        }
        Ok(Yaml::Text(text))
    }
}

fn fold_lines(lines: &[&str]) -> String {
    let mut text = String::new();
    let mut previous_blank = true;
    for line in lines {
        if line.is_empty() {
            text.push('\n');
            previous_blank = true;
            continue;
        }
        if !previous_blank && !line.starts_with(' ') {
            text.push(' ');
        } else if !previous_blank {
            text.push('\n');
        }
        text.push_str(line);
        previous_blank = false;
    }
    text
}

fn strip_comment(text: &str) -> &str {
    let bytes = text.as_bytes();
    for index in 1..bytes.len() {
        if bytes[index] == b'#' && matches!(bytes[index - 1], b' ' | b'\t') {
            return text[..index].trim_end();
        }
    }
    text.trim_end()
}

fn resolve_plain(text: &str) -> Yaml {
    match text {
        "" | "~" | "null" | "Null" | "NULL" => Yaml::Null,
        "true" | "True" | "TRUE" => Yaml::Bool(true),
        "false" | "False" | "FALSE" => Yaml::Bool(false),
        _ => Yaml::Text(text.to_owned()),
    }
}

/// Parse a quoted scalar at the start of `text`; returns the value and bytes consumed.
fn quoted_scalar(text: &str) -> Result<(String, usize), String> {
    let quote = text.chars().next().ok_or("expected a quoted scalar")?;
    let mut value = String::new();
    let mut chars = text.char_indices().skip(1).peekable();
    while let Some((index, ch)) = chars.next() {
        if ch == quote {
            if quote == '\'' && chars.peek().is_some_and(|(_, next)| *next == '\'') {
                chars.next();
                value.push('\'');
                continue;
            }
            return Ok((fold_quoted(&value), index + 1));
        }
        if quote == '"' && ch == '\\' {
            let Some((_, escaped)) = chars.next() else {
                break;
            };
            match escaped {
                'n' => value.push('\n'),
                't' => value.push('\t'),
                'r' => value.push('\r'),
                '0' => value.push('\0'),
                '"' | '\\' | '/' | ' ' => value.push(escaped),
                'u' | 'x' | 'U' => {
                    let width = match escaped {
                        'x' => 2,
                        'u' => 4,
                        _ => 8,
                    };
                    let digits: String = (0..width)
                        .filter_map(|_| chars.next().map(|(_, digit)| digit))
                        .collect();
                    let decoded = u32::from_str_radix(&digits, 16)
                        .ok()
                        .and_then(char::from_u32)
                        .ok_or("invalid escape in a double-quoted scalar")?;
                    value.push(decoded);
                }
                '\n' => {}
                _ => return Err("invalid escape in a double-quoted scalar".into()),
            }
            continue;
        }
        value.push(ch);
    }
    Err("unterminated quoted scalar".into())
}

/// Fold raw newlines inside a multi-line quoted scalar the way YAML does.
fn fold_quoted(value: &str) -> String {
    if !value.contains('\n') {
        return value.to_owned();
    }
    let lines: Vec<&str> = value.split('\n').collect();
    let mut out = String::new();
    let mut blank_run = 0;
    for (index, line) in lines.iter().enumerate() {
        let line = if index == 0 {
            line.trim_end()
        } else if index + 1 == lines.len() {
            line.trim_start()
        } else {
            line.trim()
        };
        if index > 0 && line.is_empty() && index + 1 < lines.len() {
            blank_run += 1;
            continue;
        }
        if index > 0 {
            if blank_run > 0 {
                out.push_str(&"\n".repeat(blank_run));
            } else {
                out.push(' ');
            }
        }
        blank_run = 0;
        out.push_str(line);
    }
    out
}

enum FlowError {
    Unterminated(&'static str),
    Invalid(String),
}

fn flow_value(text: &str) -> Result<Yaml, FlowError> {
    let mut parser = FlowParser { text, pos: 0 };
    let value = parser.value()?;
    parser.skip_spaces();
    let rest = &text[parser.pos..];
    if !rest.is_empty() && !rest.starts_with('#') {
        return Err(FlowError::Invalid(
            "unexpected text after a flow collection".into(),
        ));
    }
    Ok(value)
}

struct FlowParser<'a> {
    text: &'a str,
    pos: usize,
}

impl FlowParser<'_> {
    fn skip_spaces(&mut self) {
        let rest = &self.text[self.pos..];
        self.pos += rest.len() - rest.trim_start().len();
    }

    fn value(&mut self) -> Result<Yaml, FlowError> {
        self.skip_spaces();
        let rest = &self.text[self.pos..];
        match rest.chars().next() {
            Some('[') => self.sequence(),
            Some('{') => self.mapping(),
            Some('"' | '\'') => match quoted_scalar(rest) {
                Ok((value, consumed)) => {
                    self.pos += consumed;
                    Ok(Yaml::Text(value))
                }
                Err(_) => Err(FlowError::Unterminated("scalar")),
            },
            Some('&' | '*' | '!') => Err(FlowError::Invalid(
                "anchors, aliases and tags are not supported in metadata".into(),
            )),
            _ => {
                let end = rest.find([',', ']', '}']).unwrap_or(rest.len());
                let plain = rest[..end].trim();
                self.pos += end;
                Ok(resolve_plain(plain))
            }
        }
    }

    fn sequence(&mut self) -> Result<Yaml, FlowError> {
        self.pos += 1;
        let mut items = Vec::new();
        loop {
            self.skip_spaces();
            match self.text[self.pos..].chars().next() {
                None => return Err(FlowError::Unterminated("sequence")),
                Some(']') => {
                    self.pos += 1;
                    return Ok(Yaml::Sequence(items));
                }
                Some(',') => {
                    self.pos += 1;
                }
                _ => {
                    let item = self.value()?;
                    items.push(item);
                }
            }
        }
    }

    fn mapping(&mut self) -> Result<Yaml, FlowError> {
        self.pos += 1;
        let mut entries: Vec<(String, Yaml)> = Vec::new();
        loop {
            self.skip_spaces();
            let rest = &self.text[self.pos..];
            match rest.chars().next() {
                None => return Err(FlowError::Unterminated("mapping")),
                Some('}') => {
                    self.pos += 1;
                    return Ok(Yaml::Mapping(entries));
                }
                Some(',') => {
                    self.pos += 1;
                }
                _ => {
                    let Some(colon) = rest.find(':') else {
                        return Err(FlowError::Unterminated("mapping"));
                    };
                    let key = rest[..colon].trim().trim_matches(['"', '\'']).to_owned();
                    self.pos += colon + 1;
                    let value = self.value()?;
                    entries.retain(|(existing, _)| *existing != key);
                    entries.push((key, value));
                }
            }
        }
    }
}
