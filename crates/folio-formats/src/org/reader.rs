use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{
    Alignment, Attr, Block, Cell, ColumnSpec, Document, Inline, ListAttributes,
    ListNumberDelimiter, ListNumberStyle, MediaReference, MetaValue, Row, Table, TableBody,
    TableFoot, TableHead, Target,
};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::collections::{BTreeMap, HashMap};

pub const MAX_INPUT_BYTES: usize = 8 * 1024 * 1024;
const MAX_LINES: usize = 100_000;

fn normalize_source(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<std::borrow::Cow<'_, str>, FormatError> {
    if tab_stop == 0 {
        return Err(FormatError::new(
            "org",
            "tab stop must be greater than zero",
        ));
    }
    if !source.contains('\r') && !source.contains('\t') && !source.starts_with('\u{feff}') {
        return Ok(std::borrow::Cow::Borrowed(source));
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut normalized = String::with_capacity(source.len().min(MAX_INPUT_BYTES));
    let mut column = 0usize;
    for ch in source.chars() {
        if ch == '\r' {
            continue;
        }
        if ch == '\t' && !preserve_tabs {
            let width = tab_stop - column % tab_stop;
            if normalized.len().saturating_add(width) > MAX_INPUT_BYTES {
                return Err(FormatError::new(
                    "org",
                    "expanded source exceeds the 8 MiB reader limit",
                ));
            }
            normalized.extend(std::iter::repeat_n(' ', width));
            column = column.saturating_add(width);
        } else {
            if normalized.len().saturating_add(ch.len_utf8()) > MAX_INPUT_BYTES {
                return Err(FormatError::new(
                    "org",
                    "normalized source exceeds the 8 MiB reader limit",
                ));
            }
            normalized.push(ch);
            if ch == '\n' {
                column = 0;
            } else {
                column = column.saturating_add(1);
            }
        }
    }
    Ok(std::borrow::Cow::Owned(normalized))
}
const MAX_NESTING: usize = 64;

#[derive(Clone, Copy, Debug, Default)]
struct Extensions {
    smart: bool,
    smart_quotes: bool,
    special_strings: bool,
    task_lists: bool,
    fancy_lists: bool,
    auto_identifiers: bool,
}

impl Extensions {
    fn from_options(options: &FormatOptions) -> Result<Self, FormatError> {
        let mut ext = Self {
            special_strings: true,
            task_lists: true,
            auto_identifiers: true,
            ..Self::default()
        };
        let mut seen = std::collections::HashSet::new();
        for override_ in &options.extensions {
            if !Self::supports(&override_.name) {
                return Err(FormatError::new(
                    "org",
                    format!("unsupported extension {:?}", override_.name),
                ));
            }
            if !seen.insert(override_.name.as_str()) {
                return Err(FormatError::new(
                    "org",
                    format!(
                        "extension {:?} was specified more than once",
                        override_.name
                    ),
                ));
            }
            match override_.name.as_str() {
                "auto_identifiers" => ext.auto_identifiers = override_.enabled,
                "smart" => ext.smart = override_.enabled,
                "smart_quotes" => ext.smart_quotes = override_.enabled,
                "special_strings" => ext.special_strings = override_.enabled,
                "task_lists" => ext.task_lists = override_.enabled,
                "fancy_lists" => ext.fancy_lists = override_.enabled,
                _ => unreachable!("supports and dispatch must stay synchronized"),
            }
        }
        Ok(ext)
    }

    fn supports(name: &str) -> bool {
        matches!(
            name,
            "auto_identifiers"
                | "fancy_lists"
                | "smart"
                | "smart_quotes"
                | "special_strings"
                | "task_lists"
        )
    }

    fn smart_quotes(self) -> bool {
        self.smart || self.smart_quotes
    }

    fn special_strings(self) -> bool {
        self.smart || self.special_strings
    }
}

#[derive(Clone, Copy, Debug)]
pub struct OrgReader;

impl Reader for OrgReader {
    fn supports_extension(&self, name: &str) -> bool {
        Extensions::supports(name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        if source.len() > MAX_INPUT_BYTES {
            return Err(FormatError::new("org", "input exceeds 8 MiB limit"));
        }
        let source = std::str::from_utf8(source).map_err(|error| {
            FormatError::new("org", format!("input is not valid UTF-8: {error}"))
        })?;
        let source =
            normalize_source(source, options.tab_stop.unwrap_or(4), options.preserve_tabs)?;
        let lines: Vec<&str> = source.lines().collect();
        if lines.len() > MAX_LINES {
            return Err(FormatError::new("org", "input exceeds 100000 line limit"));
        }
        let extensions = Extensions::from_options(options)?;
        let mut document = Parser::new(&lines, extensions).parse()?;
        resolve_org_images(&mut document, context)?;
        Ok(document)
    }
}

struct Parser<'a> {
    lines: &'a [&'a str],
    extensions: Extensions,
    metadata: BTreeMap<String, MetaValue>,
    footnote_definitions: HashMap<String, Vec<&'a str>>,
    footnotes: HashMap<String, Vec<Block>>,
    active_footnotes: std::collections::HashSet<String>,
}

impl<'a> Parser<'a> {
    fn new(lines: &'a [&'a str], extensions: Extensions) -> Self {
        Self {
            lines,
            extensions,
            metadata: BTreeMap::new(),
            footnote_definitions: HashMap::new(),
            footnotes: HashMap::new(),
            active_footnotes: std::collections::HashSet::new(),
        }
    }

    fn parse(mut self) -> Result<Document, FormatError> {
        self.collect_footnotes();
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        document.metadata = self.collect_metadata();
        self.metadata = document.metadata.clone();
        let blocks = self.parse_blocks(0, 0, self.lines.len(), false)?;
        document.blocks = blocks;
        Ok(document)
    }

    fn collect_metadata(&self) -> BTreeMap<String, MetaValue> {
        let mut metadata = BTreeMap::new();
        for line in self.lines {
            let Some((key, value)) = keyword(line) else {
                if !line.trim().is_empty() && !line.trim_start().starts_with('#') {
                    break;
                }
                continue;
            };
            let key = key.to_ascii_lowercase();
            if matches!(key.as_str(), "title" | "author" | "date" | "keywords") {
                metadata.insert(
                    key,
                    MetaValue::Inlines(parse_inlines(value, self.extensions)),
                );
            }
        }
        metadata
    }

    fn collect_footnotes(&mut self) {
        let mut index = 0;
        while index < self.lines.len() {
            let trimmed = self.lines[index].trim_start();
            if let Some((label, body)) = footnote_definition(trimmed) {
                let mut content = vec![body];
                index += 1;
                while index < self.lines.len() {
                    let line = self.lines[index];
                    if line.trim().is_empty() {
                        if index + 1 < self.lines.len() && self.lines[index + 1].starts_with("  ") {
                            content.push("");
                            index += 1;
                            continue;
                        }
                        break;
                    }
                    if line.starts_with("  ") || line.starts_with('\t') {
                        content.push(line.trim_start());
                        index += 1;
                    } else {
                        break;
                    }
                }
                self.footnote_definitions.insert(label.to_owned(), content);
            } else {
                index += 1;
            }
        }
    }

    fn parse_blocks(
        &mut self,
        mut index: usize,
        end: usize,
        end_limit: usize,
        _in_footnote: bool,
    ) -> Result<Vec<Block>, FormatError> {
        if end > MAX_NESTING {
            return Err(FormatError::new("org", "block nesting exceeds 64 levels"));
        }
        let mut blocks = Vec::new();
        while index < end_limit {
            let line = self.lines[index];
            let trimmed = line.trim();
            if trimmed.is_empty() || footnote_definition(trimmed).is_some() {
                index += 1;
                continue;
            }
            if let Some((level, title)) = heading(line) {
                let (block, after) = self.parse_heading(index, level, title)?;
                blocks.push(block);
                index = after;
                continue;
            }
            if trimmed.to_ascii_lowercase().starts_with("#+begin_src") {
                let (block, after) = self.parse_source_block(index, end_limit);
                blocks.push(block);
                index = after;
                continue;
            }
            if trimmed.eq_ignore_ascii_case("#+begin_quote") {
                let (inner, after) = self.parse_quote(index + 1, end_limit, end + 1)?;
                blocks.push(Block::BlockQuote(inner));
                index = after;
                continue;
            }
            if trimmed.starts_with('|') {
                let (table, after) = self.parse_table(index);
                blocks.push(Block::Table(Box::new(table)));
                index = after;
                continue;
            }
            if let Some((ordered, marker, content)) = list_marker(line, self.extensions.fancy_lists)
            {
                let (block, after) =
                    self.parse_list(index, end_limit, ordered, marker, content, end + 1)?;
                blocks.push(block);
                index = after;
                continue;
            }
            if is_rule(trimmed) {
                blocks.push(Block::HorizontalRule);
                index += 1;
                continue;
            }
            if keyword(line).is_some() {
                index += 1;
                continue;
            }
            let start = index;
            let mut paragraph = Vec::new();
            while index < end_limit {
                let current = self.lines[index];
                let current_trimmed = current.trim();
                if current_trimmed.is_empty()
                    || heading(current).is_some()
                    || current_trimmed.starts_with("#+begin_src")
                    || current_trimmed.eq_ignore_ascii_case("#+begin_quote")
                    || current_trimmed.starts_with('|')
                    || list_marker(current, self.extensions.fancy_lists).is_some()
                    || is_rule(current_trimmed)
                    || keyword(current).is_some()
                    || footnote_definition(current_trimmed).is_some()
                {
                    break;
                }
                paragraph.push(current.trim());
                index += 1;
            }
            if index == start {
                // Unknown directives and malformed constructs remain observable
                // as source text rather than being silently discarded.
                blocks.push(Block::Para(parse_inlines(trimmed, self.extensions)));
                index += 1;
            } else {
                let joined = paragraph.join("\n");
                blocks.push(Block::Para(self.parse_inline_notes(&joined, end)?));
            }
        }
        let _ = end;
        Ok(blocks)
    }

    fn parse_heading(
        &mut self,
        index: usize,
        level: usize,
        title: &str,
    ) -> Result<(Block, usize), FormatError> {
        let mut attr = Attr::empty();
        let mut inlines = Vec::new();
        let mut title = title.trim();
        let tags = if let Some((before, tags)) = trailing_tags(title) {
            title = before.trim_end();
            tags
        } else {
            Vec::new()
        };
        let mut title_words = title.splitn(2, char::is_whitespace);
        let first = title_words.next().unwrap_or_default();
        let todo = matches!(first, "TODO" | "DONE" | "NEXT" | "WAITING" | "CANCELLED");
        if todo {
            inlines.push(Inline::Span(
                Attr {
                    identifier: String::new(),
                    classes: vec![first.to_ascii_lowercase(), first.to_owned()],
                    key_values: Vec::new(),
                },
                vec![Inline::Str(first.to_owned())],
            ));
            if let Some(rest) = title_words.next() {
                inlines.push(Inline::Space);
                inlines.extend(parse_inlines(rest.trim_start(), self.extensions));
            }
        } else {
            inlines.extend(parse_inlines(title, self.extensions));
        }
        if self.extensions.auto_identifiers {
            let visible_title = if todo {
                title
                    .split_once(char::is_whitespace)
                    .map_or(title, |(_, rest)| rest.trim())
            } else {
                title
            };
            attr.identifier = org_identifier(visible_title);
        }
        if !tags.is_empty() {
            inlines.push(Inline::Space);
            for (index, tag) in tags.iter().enumerate() {
                if index > 0 {
                    inlines.push(Inline::Str("\u{00a0}".to_owned()));
                }
                inlines.push(Inline::Span(
                    Attr {
                        identifier: String::new(),
                        classes: vec!["tag".to_owned()],
                        key_values: vec![("tag-name".to_owned(), tag.clone())],
                    },
                    vec![Inline::SmallCaps(vec![Inline::Str(tag.clone())])],
                ));
            }
        }
        let mut after = index + 1;
        if after < self.lines.len() && self.lines[after].trim() == ":PROPERTIES:" {
            after += 1;
            while after < self.lines.len() && self.lines[after].trim() != ":END:" {
                let property = self.lines[after].trim();
                if let Some((key, value)) = property_line(property) {
                    if key.eq_ignore_ascii_case("CUSTOM_ID") {
                        attr.identifier = value.to_owned();
                    } else {
                        attr.key_values
                            .push((key.to_ascii_lowercase(), value.to_owned()));
                    }
                }
                after += 1;
            }
            if after < self.lines.len() {
                after += 1;
            }
        }
        // Headline hierarchy is represented directly by header levels in the
        // Pandoc AST, not by nesting child blocks beneath each header.
        Ok((Block::Header(level as i64, attr, inlines), after))
    }

    fn parse_source_block(&self, index: usize, end: usize) -> (Block, usize) {
        let line = self.lines[index].trim();
        let header = line
            .strip_prefix("#+begin_src")
            .or_else(|| line.strip_prefix("#+BEGIN_SRC"))
            .unwrap_or("")
            .trim();
        let mut words = header.split_whitespace();
        let language = words.next().unwrap_or_default();
        let mut attr = Attr::empty();
        if !language.is_empty() {
            attr.classes.push(language.to_owned());
        }
        while let Some(word) = words.next() {
            if let Some((key, value)) = word.strip_prefix(':').and_then(|s| s.split_once('=')) {
                attr.key_values.push((key.to_owned(), value.to_owned()));
            } else if let Some(key) = word.strip_prefix(':') {
                if let Some(value) = words.next() {
                    attr.key_values.push((key.to_owned(), value.to_owned()));
                }
            }
        }
        let mut code = Vec::new();
        let mut cursor = index + 1;
        while cursor < end && !self.lines[cursor].trim().eq_ignore_ascii_case("#+end_src") {
            code.push(self.lines[cursor]);
            cursor += 1;
        }
        if cursor == end {
            // Pandoc treats an unterminated src opener as raw Org and parses
            // the remaining lines normally; preserve its recovery behavior.
            return (
                Block::RawBlock("org".to_owned(), line.to_owned()),
                index + 1,
            );
        }
        let mut text = code.join("\n");
        if !code.is_empty() {
            text.push('\n');
        }
        (Block::CodeBlock(attr, text), cursor + 1)
    }

    fn parse_quote(
        &mut self,
        mut index: usize,
        end: usize,
        depth: usize,
    ) -> Result<(Vec<Block>, usize), FormatError> {
        let body_start = index;
        while index < end && !self.lines[index].trim().eq_ignore_ascii_case("#+end_quote") {
            index += 1;
        }
        let body = self.lines[body_start..index].to_vec();
        let mut inner_parser = Parser::new(&body, self.extensions);
        inner_parser.metadata = self.metadata.clone();
        inner_parser.footnote_definitions = self.footnote_definitions.clone();
        let blocks = inner_parser.parse_blocks(0, depth, body.len(), false)?;
        self.footnotes.extend(inner_parser.footnotes);
        Ok((blocks, if index < end { index + 1 } else { index }))
    }

    fn parse_table(&self, start: usize) -> (Table, usize) {
        let mut rows = Vec::new();
        let mut index = start;
        let mut header = true;
        while index < self.lines.len() {
            let line = self.lines[index].trim();
            if !line.starts_with('|') {
                break;
            }
            if line
                .chars()
                .all(|c| matches!(c, '|' | '+' | '-' | ':' | ' '))
            {
                header = false;
                index += 1;
                continue;
            }
            let cells = split_org_row(line)
                .into_iter()
                .map(|cell| Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: 1,
                    column_span: 1,
                    blocks: vec![Block::Plain(parse_inlines(&cell, self.extensions))],
                })
                .collect::<Vec<_>>();
            if rows.is_empty() && !header {
                header = true;
            }
            rows.push((cells, header));
            index += 1;
        }
        let width = rows.iter().map(|(row, _)| row.len()).max().unwrap_or(0);
        let mut head_rows = Vec::new();
        let mut body_rows = Vec::new();
        let mut in_head = true;
        for (mut cells, was_header) in rows {
            cells.resize_with(width, || Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: vec![Block::Plain(Vec::new())],
            });
            if was_header && in_head {
                head_rows.push(Row {
                    attr: Attr::empty(),
                    cells,
                });
            } else {
                in_head = false;
                body_rows.push(Row {
                    attr: Attr::empty(),
                    cells,
                });
            }
        }
        let columns = vec![
            ColumnSpec {
                alignment: Alignment::Default,
                width: None
            };
            width
        ];
        let table = Table {
            attr: Attr::empty(),
            caption: folio_core::model::Caption {
                short: None,
                long: Vec::new(),
            },
            columns,
            head: TableHead {
                attr: Attr::empty(),
                rows: head_rows,
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows,
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        };
        (table, index)
    }

    fn parse_list(
        &mut self,
        mut index: usize,
        end: usize,
        ordered: bool,
        first_marker: &str,
        first_content: &str,
        depth: usize,
    ) -> Result<(Block, usize), FormatError> {
        if depth > MAX_NESTING {
            return Err(FormatError::new("org", "list nesting exceeds 64 levels"));
        }
        let start = first_marker.parse::<i64>().unwrap_or(1);
        let mut items = Vec::new();
        let mut content = first_content.to_owned();
        loop {
            if self.extensions.task_lists {
                content = task_item(content);
            }
            items.push(vec![Block::Plain(
                self.parse_inline_notes(&content, depth)?,
            )]);
            index += 1;
            if index >= end {
                break;
            }
            if let Some((next_ordered, marker, next_content)) =
                list_marker(self.lines[index], self.extensions.fancy_lists)
            {
                if next_ordered != ordered
                    || (ordered
                        && marker.parse::<i64>().unwrap_or(start) != start + items.len() as i64)
                {
                    break;
                }
                content = next_content.to_owned();
            } else {
                break;
            }
        }
        let block = if ordered {
            Block::OrderedList(
                ListAttributes {
                    start,
                    style: if first_marker.chars().all(|c| c.is_ascii_digit()) {
                        ListNumberStyle::Decimal
                    } else {
                        ListNumberStyle::LowerAlpha
                    },
                    delimiter: ListNumberDelimiter::Period,
                },
                items,
            )
        } else {
            Block::BulletList(items)
        };
        Ok((block, index))
    }

    fn parse_inline_notes(&mut self, text: &str, depth: usize) -> Result<Vec<Inline>, FormatError> {
        if depth > MAX_NESTING {
            return Err(FormatError::new("org", "inline nesting exceeds 64 levels"));
        }
        let mut output = Vec::new();
        let mut rest = text;
        while let Some(open) = rest.find("[fn:") {
            output.extend(parse_inlines(&rest[..open], self.extensions));
            let after = &rest[open + 4..];
            let Some(close) = after.find(']') else {
                output.extend(parse_inlines(&rest[open..], self.extensions));
                return Ok(output);
            };
            let label = &after[..close];
            let definition = self.footnote_definitions.get(label).cloned();
            let blocks = if let Some(lines) = definition {
                if self.active_footnotes.insert(label.to_owned()) {
                    let mut p = Parser::new(&lines, self.extensions);
                    p.footnote_definitions = self.footnote_definitions.clone();
                    p.active_footnotes.insert(label.to_owned());
                    let result = p.parse_blocks(0, depth + 1, lines.len(), true)?;
                    self.active_footnotes.remove(label);
                    self.footnotes.insert(label.to_owned(), result.clone());
                    result
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };
            output.push(Inline::Note(blocks));
            rest = &after[close + 1..];
        }
        output.extend(parse_inlines(rest, self.extensions));
        Ok(output)
    }
}

fn keyword(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    let rest = line.strip_prefix("#+")?;
    let (key, value) = rest.split_once(':')?;
    Some((key.trim(), value.trim()))
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    let stars = trimmed.bytes().take_while(|byte| *byte == b'*').count();
    (stars > 0 && stars <= 6 && trimmed.as_bytes().get(stars) == Some(&b' '))
        .then(|| (stars, &trimmed[stars..]))
}

fn trailing_tags(title: &str) -> Option<(&str, Vec<String>)> {
    let end = title.rfind(':')?;
    if end == 0 || !title[end + 1..].is_empty() {
        return None;
    }
    let start = title[..end].rfind(' ').map_or(0, |position| position + 1);
    let tags = &title[start..=end];
    let values = tags
        .split(':')
        .filter(|tag| !tag.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    (!values.is_empty()).then(|| (&title[..start], values))
}

fn org_identifier(value: &str) -> String {
    let mut identifier = String::new();
    let mut pending_dash = false;
    for ch in value.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '.' {
            if pending_dash && !identifier.is_empty() {
                identifier.push('-');
            }
            for lower in ch.to_lowercase() {
                identifier.push(lower);
            }
            pending_dash = false;
        } else if ch.is_whitespace() || ch == '-' {
            pending_dash = true;
        }
    }
    identifier
}

fn property_line(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix(':')?;
    let (key, value) = rest.split_once(':')?;
    Some((key.trim(), value.trim()))
}

fn footnote_definition(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("[fn:")?;
    let close = rest.find(']')?;
    let after = rest[close + 1..].trim_start();
    Some((&rest[..close], after))
}

fn list_marker(line: &str, fancy: bool) -> Option<(bool, &str, &str)> {
    let trimmed = line.trim_start();
    let marker_end = trimmed.find(char::is_whitespace)?;
    let marker = &trimmed[..marker_end];
    let content = trimmed[marker_end..].trim_start();
    if matches!(marker, "-" | "+" | "*") {
        return Some((false, marker, content));
    }
    let (digits, delim) = marker.split_at(marker.len().saturating_sub(1));
    if delim != "." && delim != ")" {
        return None;
    }
    if digits.parse::<i64>().is_ok()
        || (fancy && digits.len() == 1 && digits.chars().all(|c| c.is_ascii_alphabetic()))
    {
        Some((true, digits, content))
    } else {
        None
    }
}

fn is_rule(line: &str) -> bool {
    line.len() >= 5 && line.chars().all(|c| c == '-')
}

fn split_org_row(line: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut chars = line.trim_matches('|').chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'|') {
            current.push('|');
            chars.next();
        } else if ch == '|' {
            cells.push(current.trim().replace("\\vert{}", "|"));
            current.clear();
        } else {
            current.push(ch);
        }
    }
    cells.push(current.trim().replace("\\vert{}", "|"));
    cells
}

fn task_item(mut text: String) -> String {
    for (marker, glyph) in [
        ("[ ] ", "☐ "),
        ("[X] ", "☒ "),
        ("[x] ", "☒ "),
        ("[-] ", "☐ "),
    ] {
        if let Some(rest) = text.strip_prefix(marker) {
            text = format!("{glyph}{rest}");
            break;
        }
    }
    text
}

fn parse_inlines(text: &str, extensions: Extensions) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut buffer = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        if extensions.smart_quotes() {
            if let Some((consumed, inline)) = parse_smart_quote(rest, extensions) {
                flush_text(&mut buffer, &mut out, extensions);
                out.push(inline);
                rest = &rest[consumed..];
                continue;
            }
        }
        if let Some((consumed, inline)) = parse_link(rest) {
            flush_text(&mut buffer, &mut out, extensions);
            out.push(inline);
            rest = &rest[consumed..];
            continue;
        }
        if rest.starts_with("~") || rest.starts_with('=') {
            let marker = &rest[..1];
            if let Some(end) = rest[1..].find(marker) {
                flush_text(&mut buffer, &mut out, extensions);
                out.push(Inline::Code(Attr::empty(), rest[1..end + 1].to_owned()));
                rest = &rest[end + 2..];
                continue;
            }
        }
        if rest.starts_with("\\vert{}") {
            buffer.push('|');
            rest = &rest[7..];
            continue;
        }
        if let Some((marker, kind)) = emphasis_start(rest) {
            if let Some(end) = rest[marker.len()..].find(marker) {
                flush_text(&mut buffer, &mut out, extensions);
                let inner = parse_inlines(&rest[marker.len()..marker.len() + end], extensions);
                out.push(match kind {
                    'i' => Inline::Emph(inner),
                    'b' => Inline::Strong(inner),
                    'u' => Inline::Underline(inner),
                    's' => Inline::Strikeout(inner),
                    _ => Inline::Str(String::new()),
                });
                rest = &rest[marker.len() + end + marker.len()..];
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        buffer.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    flush_text(&mut buffer, &mut out, extensions);
    out
}

fn emphasis_start(rest: &str) -> Option<(&'static str, char)> {
    for (marker, kind) in [("*", 'b'), ("/", 'i'), ("_", 'u'), ("+", 's')] {
        if rest.starts_with(marker) && rest.len() > 1 && !rest[1..].starts_with(char::is_whitespace)
        {
            return Some((marker, kind));
        }
    }
    None
}

fn parse_smart_quote(rest: &str, extensions: Extensions) -> Option<(usize, Inline)> {
    let quote = rest.chars().next()?;
    let quote_type = match quote {
        '"' => folio_core::model::QuoteType::DoubleQuote,
        '\'' => folio_core::model::QuoteType::SingleQuote,
        _ => return None,
    };
    let end = rest[quote.len_utf8()..].find(quote)? + quote.len_utf8();
    if end == quote.len_utf8() {
        return None;
    }
    let mut inner_options = extensions;
    inner_options.smart = false;
    inner_options.smart_quotes = false;
    Some((
        end + quote.len_utf8(),
        Inline::Quoted(
            quote_type,
            parse_inlines(&rest[quote.len_utf8()..end], inner_options),
        ),
    ))
}

fn parse_link(rest: &str) -> Option<(usize, Inline)> {
    let after = rest.strip_prefix("[[")?;
    let end = after.find("]] ").or_else(|| after.find("]]"))?;
    let raw = &after[..end];
    let (target, label) = raw
        .split_once("][")
        .map_or((raw, None), |(target, label)| (target, Some(label)));
    let url = target.strip_prefix("file:").unwrap_or(target);
    let is_image = label.is_none() && is_image_target(url);
    let inlines = label.map_or_else(
        || {
            if is_image {
                Vec::new()
            } else {
                vec![Inline::Str(target.to_owned())]
            }
        },
        |label| parse_inlines(label, Extensions::default()),
    );
    let inline = if is_image {
        Inline::Image(
            Attr::empty(),
            inlines,
            Target {
                url: url.to_owned(),
                title: String::new(),
            },
        )
    } else {
        Inline::Link(
            Attr::empty(),
            inlines,
            Target {
                url: url.to_owned(),
                title: String::new(),
            },
        )
    };
    Some((2 + end + 2, inline))
}

fn is_image_target(url: &str) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    [
        ".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", ".bmp", ".tif", ".tiff",
    ]
    .iter()
    .any(|extension| path.ends_with(extension))
}

fn flush_text(buffer: &mut String, out: &mut Vec<Inline>, extensions: Extensions) {
    if buffer.is_empty() {
        return;
    }
    let value = if extensions.special_strings() {
        special_strings(buffer)
    } else {
        buffer.clone()
    };
    let leading_space = value.chars().next().is_some_and(char::is_whitespace);
    let trailing_space = value.chars().last().is_some_and(char::is_whitespace);
    if leading_space && !matches!(out.last(), Some(Inline::Space | Inline::SoftBreak)) {
        out.push(Inline::Space);
    }
    let words = value.split_whitespace().collect::<Vec<_>>();
    for (index, word) in words.iter().enumerate() {
        if index > 0 {
            out.push(Inline::Space);
        }
        out.push(Inline::Str((*word).to_owned()));
    }
    if trailing_space && !matches!(out.last(), Some(Inline::Space | Inline::SoftBreak)) {
        out.push(Inline::Space);
    }
    buffer.clear();
}

fn special_strings(value: &str) -> String {
    value
        .replace("---", "—")
        .replace("--", "–")
        .replace("...", "…")
        .replace("\\-", "\u{00ad}")
}

fn resolve_org_images(
    document: &mut Document,
    context: &mut ConversionContext,
) -> Result<(), FormatError> {
    let mut assets = Vec::new();
    resolve_org_blocks(&mut document.blocks, context, &mut assets)?;
    for value in document.metadata.values_mut() {
        resolve_org_metadata(value, context, &mut assets)?;
    }
    for (asset, logical_path) in assets {
        let digest = asset.digest;
        document
            .media
            .insert(asset)
            .map_err(|error| FormatError::new("org", error.to_string()))?;
        document.media_references.push(MediaReference {
            logical_path,
            digest,
        });
    }
    Ok(())
}

fn resolve_org_metadata(
    value: &mut MetaValue,
    context: &mut ConversionContext,
    assets: &mut Vec<(folio_core::model::MediaAsset, String)>,
) -> Result<(), FormatError> {
    match value {
        MetaValue::Map(values) => {
            for child in values.values_mut() {
                resolve_org_metadata(child, context, assets)?;
            }
        }
        MetaValue::List(values) => {
            for child in values {
                resolve_org_metadata(child, context, assets)?;
            }
        }
        MetaValue::Inlines(inlines) => resolve_org_inlines(inlines, context, assets)?,
        MetaValue::Blocks(blocks) => resolve_org_blocks(blocks, context, assets)?,
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
    Ok(())
}

fn resolve_org_blocks(
    blocks: &mut [Block],
    context: &mut ConversionContext,
    assets: &mut Vec<(folio_core::model::MediaAsset, String)>,
) -> Result<(), FormatError> {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                resolve_org_inlines(inlines, context, assets)?;
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    resolve_org_inlines(line, context, assets)?;
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                resolve_org_blocks(children, context, assets)?;
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    resolve_org_blocks(item, context, assets)?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    resolve_org_inlines(term, context, assets)?;
                    for definition in definitions {
                        resolve_org_blocks(definition, context, assets)?;
                    }
                }
            }
            Block::Table(table) => {
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        resolve_org_blocks(&mut cell.blocks, context, assets)?;
                    }
                }
            }
            Block::Figure(_, caption, children) => {
                if let Some(short) = &mut caption.short {
                    resolve_org_inlines(short, context, assets)?;
                }
                resolve_org_blocks(&mut caption.long, context, assets)?;
                resolve_org_blocks(children, context, assets)?;
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
    Ok(())
}

fn resolve_org_inlines(
    inlines: &mut [Inline],
    context: &mut ConversionContext,
    assets: &mut Vec<(folio_core::model::MediaAsset, String)>,
) -> Result<(), FormatError> {
    for inline in inlines {
        match inline {
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _) => resolve_org_inlines(children, context, assets)?,
            Inline::Image(_, children, target) => {
                resolve_org_inlines(children, context, assets)?;
                // Resource access is capability-gated. If the caller has not
                // granted this local path, keep the image reference in the AST
                // and leave the media side table empty rather than widening
                // filesystem access or rejecting otherwise readable Org text.
                if let Ok(ResolvedResource::Embedded { asset, .. }) = context.resolve(&target.url) {
                    let logical_path = asset.logical_paths.first().cloned().ok_or_else(|| {
                        FormatError::new("org", "resolved image has no logical media path")
                    })?;
                    assets.push((asset, logical_path));
                }
            }
            Inline::Cite(citations, children) => {
                resolve_org_inlines(children, context, assets)?;
                for citation in citations {
                    resolve_org_inlines(&mut citation.prefix, context, assets)?;
                    resolve_org_inlines(&mut citation.suffix, context, assets)?;
                }
            }
            Inline::Note(blocks) => resolve_org_blocks(blocks, context, assets)?,
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
    Ok(())
}
