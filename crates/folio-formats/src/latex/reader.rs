//! Bounded, non-executing LaTeX reader for Folioforge's document model.
mod env;
mod media;
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tiki::identifiers::{IdentifierOptions, IdentifierRegistry};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, ListAttributes,
    ListNumberDelimiter, ListNumberStyle, MathType, MediaStore, MetaValue, Row, Table, TableBody,
    TableFoot, TableHead,
};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;

const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;
const MAX_NESTING: usize = 64;
const MAX_MACRO_EXPANSIONS: usize = 100_000;
const EXTENSIONS: &[&str] = &[
    "ascii_identifiers",
    "auto_identifiers",
    "east_asian_line_breaks",
    "empty_paragraphs",
    "gfm_auto_identifiers",
    "latex_macros",
    "literate_haskell",
    "raw_tex",
    "smart",
    "task_lists",
];

pub struct LatexReader;

impl Reader for LatexReader {
    fn supports_extension(&self, name: &str) -> bool {
        EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(error(format!(
                "input exceeds the {} byte limit",
                MAX_SOURCE_BYTES
            )));
        }
        let text = std::str::from_utf8(source)
            .map_err(|e| error(format!("input is not valid UTF-8: {e}")))?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut ext = Extensions {
            raw_tex: false,
            macros: true,
            auto_ids: true,
            smart: true,
        };
        for item in &options.extensions {
            match item.name.as_str() {
                "raw_tex" => ext.raw_tex = item.enabled,
                "latex_macros" => ext.macros = item.enabled,
                "auto_identifiers" => ext.auto_ids = item.enabled,
                "smart" => ext.smart = item.enabled,
                "ascii_identifiers"
                | "gfm_auto_identifiers"
                | "east_asian_line_breaks"
                | "empty_paragraphs"
                | "literate_haskell"
                | "task_lists"
                    if !item.enabled => {}
                "ascii_identifiers"
                | "gfm_auto_identifiers"
                | "east_asian_line_breaks"
                | "empty_paragraphs"
                | "literate_haskell"
                | "task_lists" => {
                    return Err(error(format!(
                        "extension {:?} is not implemented by this reader",
                        item.name
                    )));
                }
                other => return Err(error(format!("unknown extension {other:?}"))),
            }
        }
        let tab_stop = options.tab_stop.unwrap_or(4);
        if tab_stop == 0 {
            return Err(error("tab stop must be greater than zero"));
        }
        let normalized = normalize_tabs(text, tab_stop, options.preserve_tabs)?;
        let (source, metadata, macros) = prepare(&normalized, ext.macros)?;
        let mut state = State {
            ext,
            macros,
            expansions: 0,
            ids: IdentifierRegistry::default(),
        };
        let mut blocks = parse_blocks(&source, &mut state, 0)?;
        let mut media = MediaStore::with_limit(128 * 1024 * 1024);
        let mut media_references = Vec::new();
        media::resolve(&mut blocks, context, &mut media, &mut media_references)?;
        let document = Document {
            api_version: vec![1, 23, 1, 2],
            metadata,
            blocks,
            media,
            media_references,
            ..Document::empty()
        };
        if let Some(diagnostic) = context.validate_document(&document).into_iter().next() {
            return Err(error(diagnostic.to_string()));
        }
        Ok(document)
    }
}

fn error(message: impl Into<String>) -> FormatError {
    FormatError::new("latex", message)
}

fn normalize_tabs(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<String, FormatError> {
    let mut normalized = String::with_capacity(source.len());
    let mut column = 0usize;
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            normalized.push('\n');
            column = 0;
        } else if ch == '\n' {
            normalized.push(ch);
            column = 0;
        } else if ch == '\t' && !preserve_tabs {
            let spaces = tab_stop - column % tab_stop;
            if normalized.len().saturating_add(spaces) > MAX_SOURCE_BYTES {
                return Err(error(format!(
                    "tab-expanded input exceeds the {MAX_SOURCE_BYTES} byte limit"
                )));
            }
            normalized.extend(std::iter::repeat_n(' ', spaces));
            column += spaces;
        } else {
            if normalized.len().saturating_add(ch.len_utf8()) > MAX_SOURCE_BYTES {
                return Err(error(format!(
                    "normalized input exceeds the {MAX_SOURCE_BYTES} byte limit"
                )));
            }
            normalized.push(ch);
            column += 1;
        }
    }
    Ok(normalized)
}

#[derive(Clone, Copy)]
struct Extensions {
    raw_tex: bool,
    macros: bool,
    auto_ids: bool,
    smart: bool,
}
#[derive(Clone)]
struct Macro {
    arguments: usize,
    replacement: String,
}
struct State {
    ext: Extensions,
    macros: BTreeMap<String, Macro>,
    expansions: usize,
    ids: IdentifierRegistry,
}

type Prepared = (String, BTreeMap<String, MetaValue>, BTreeMap<String, Macro>);

fn prepare(source: &str, expand_macros: bool) -> Result<Prepared, FormatError> {
    let mut rest = Vec::new();
    let mut metadata = BTreeMap::new();
    let mut macros = BTreeMap::new();
    for line in source.lines() {
        let trimmed = line.trim();
        let metadata_name = if trimmed.starts_with("\\title{") {
            Some("title")
        } else if trimmed.starts_with("\\author{") {
            Some("author")
        } else if trimmed.starts_with("\\date{") {
            Some("date")
        } else {
            None
        };
        if let Some(name) = metadata_name {
            if let Some(value) = command_group(trimmed, name)? {
                let inlines = parse_inlines(
                    &value,
                    &mut State {
                        ext: Extensions {
                            raw_tex: false,
                            macros: expand_macros,
                            auto_ids: true,
                            smart: true,
                        },
                        macros: BTreeMap::new(),
                        expansions: 0,
                        ids: IdentifierRegistry::default(),
                    },
                    0,
                )?;
                metadata.insert(
                    name.to_owned(),
                    if name == "author" {
                        MetaValue::List(vec![MetaValue::Inlines(inlines)])
                    } else {
                        MetaValue::Inlines(inlines)
                    },
                );
            }
            continue;
        }
        if expand_macros
            && (trimmed.starts_with("\\newcommand")
                || trimmed.starts_with("\\renewcommand")
                || trimmed.starts_with("\\providecommand"))
        {
            if let Some((name, mac)) = parse_macro(trimmed)? {
                macros.insert(name, mac);
            }
            continue;
        }
        if trimmed == "\\maketitle"
            || trimmed.starts_with("\\documentclass")
            || trimmed.starts_with("\\usepackage")
            || trimmed == "\\begin{document}"
            || trimmed == "\\end{document}"
        {
            continue;
        }
        rest.push(line.to_owned());
    }
    Ok((rest.join("\n"), metadata, macros))
}

fn command_group(line: &str, name: &str) -> Result<Option<String>, FormatError> {
    let prefix = format!("\\{name}");
    let Some(start) = line.find(&prefix).map(|p| p + prefix.len()) else {
        return Ok(None);
    };
    let tail = line[start..].trim_start();
    if !tail.starts_with('{') {
        return Ok(None);
    }
    group_at(tail, 0).map(|(value, _)| Some(value))
}

fn parse_macro(line: &str) -> Result<Option<(String, Macro)>, FormatError> {
    let Some(open) = line.find('{') else {
        return Ok(None);
    };
    let (name_group, after_name) = group_at(line, open)?;
    let name = name_group.trim().trim_start_matches('\\').to_owned();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '@') {
        return Err(error("invalid user macro name"));
    }
    let tail = &line[open + after_name..];
    let tail = tail.trim_start();
    let (arguments, tail) = if tail.starts_with('[') {
        let end = tail
            .find(']')
            .ok_or_else(|| error("unterminated macro argument count"))?;
        (
            tail[1..end]
                .parse::<usize>()
                .map_err(|_| error("invalid macro argument count"))?,
            &tail[end + 1..],
        )
    } else {
        (0, tail)
    };
    if arguments > 9 {
        return Err(error("user macros may have at most nine arguments"));
    }
    let tail = tail.trim_start();
    let (replacement, _) = group_at(tail, 0)?;
    Ok(Some((
        name,
        Macro {
            arguments,
            replacement,
        },
    )))
}

fn group_at(source: &str, start: usize) -> Result<(String, usize), FormatError> {
    let chars: Vec<char> = source.chars().collect();
    if chars.get(start) != Some(&'{') {
        return Err(error("expected a braced group"));
    }
    let mut depth = 1usize;
    let mut escaped = false;
    let mut out = String::new();
    let mut index = start + 1;
    while index < chars.len() {
        let ch = chars[index];
        if escaped {
            out.push(ch);
            escaped = false;
            index += 1;
            continue;
        }
        if ch == '\\' {
            out.push(ch);
            escaped = true;
            index += 1;
            continue;
        }
        if ch == '%' {
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
            continue;
        }
        if ch == '{' {
            depth += 1;
            out.push(ch);
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                return Ok((out, index + 1 - start));
            }
            out.push(ch);
        } else {
            out.push(ch);
        }
        index += 1;
    }
    Err(error("unexpected end of input in braced group"))
}

fn parse_blocks(source: &str, state: &mut State, depth: usize) -> Result<Vec<Block>, FormatError> {
    if depth > MAX_NESTING {
        return Err(error(format!("document nesting exceeds {MAX_NESTING}")));
    }
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i].trim();
        if line.is_empty() || line.starts_with('%') {
            i += 1;
            continue;
        }
        if let Some((level, title)) = heading(line) {
            let inlines = parse_inlines(&title, state, depth + 1)?;
            let identifier = if state.ext.auto_ids {
                state.ids.register(
                    IdentifierOptions {
                        auto: true,
                        gfm: false,
                        ascii: false,
                    },
                    &inlines,
                )
            } else {
                String::new()
            };
            out.push(Block::Header(
                level,
                Attr {
                    identifier,
                    ..Attr::empty()
                },
                inlines,
            ));
            i += 1;
            continue;
        }
        if is_control(line, "input") || is_control(line, "include") {
            return Err(error(format!(
                "unresolved include: {} (TeX files are not executed or searched implicitly)",
                line
            )));
        }
        if !state.ext.macros
            && (line.starts_with("\\newcommand")
                || line.starts_with("\\renewcommand")
                || line.starts_with("\\providecommand"))
        {
            out.push(Block::RawBlock("latex".to_owned(), line.to_owned()));
            i += 1;
            continue;
        }
        if let Some(env) = begin_env(line) {
            if line != format!("\\begin{{{env}}}") {
                return Err(error(
                    "environment opening markers must be on their own line",
                ));
            }
            let (body, end) = collect_environment(&lines, i, &env)?;
            match env.as_str() {
                "document" => out.extend(parse_blocks(&body, state, depth + 1)?),
                "quote" | "quotation" => {
                    out.push(Block::BlockQuote(parse_blocks(&body, state, depth + 1)?))
                }
                "itemize" => out.push(Block::BulletList(parse_items(&body, state, depth + 1)?)),
                "enumerate" => out.push(Block::OrderedList(
                    ListAttributes {
                        start: 1,
                        style: ListNumberStyle::DefaultStyle,
                        delimiter: ListNumberDelimiter::DefaultDelim,
                    },
                    parse_items(&body, state, depth + 1)?,
                )),
                "align" | "align*" | "equation" | "equation*" | "gather" | "gather*" => {
                    out.push(Block::Para(vec![Inline::Math(
                        MathType::DisplayMath,
                        format!("\\begin{{{env}}}\n{}\n\\end{{{env}}}", body.trim()),
                    )]))
                }
                "table" | "table*" => {
                    let caption = extract_caption(&body)?;
                    let table_body = if let Some((_, after)) = body.split_once("\\begin{tabular}") {
                        after
                            .split_once("\\end{tabular}")
                            .map(|(v, _)| v)
                            .unwrap_or(after)
                    } else {
                        return Err(error("table environment requires a tabular environment"));
                    };
                    out.push(Block::Table(Box::new(parse_tabular(
                        table_body,
                        caption,
                        state,
                        depth + 1,
                    )?)));
                }
                "tabular" => out.push(Block::Table(Box::new(parse_tabular(
                    &body,
                    Caption {
                        short: None,
                        long: Vec::new(),
                    },
                    state,
                    depth + 1,
                )?))),
                "verbatim" => out.push(Block::CodeBlock(Attr::empty(), body)),
                other if state.ext.raw_tex => out.push(Block::RawBlock(
                    "latex".to_owned(),
                    format!("\\begin{{{other}}}{body}\\end{{{other}}}"),
                )),
                other => return Err(error(format!("unsupported LaTeX environment {other:?}"))),
            }
            i = end + 1;
            continue;
        }
        let mut paragraph = vec![lines[i]];
        i += 1;
        while i < lines.len() {
            let next = lines[i].trim();
            if next.is_empty()
                || heading(next).is_some()
                || begin_env(next).is_some()
                || is_control(next, "input")
                || is_control(next, "include")
            {
                break;
            }
            paragraph.push(lines[i]);
            i += 1;
        }
        let text = paragraph.join("\n");
        let inlines = parse_inlines(&text, state, depth + 1)?;
        if !inlines.is_empty() {
            out.push(Block::Para(inlines));
        }
    }
    Ok(out)
}

fn heading(line: &str) -> Option<(i64, String)> {
    for (command, level) in [
        ("\\chapter", 1),
        ("\\section", 1),
        ("\\subsection", 2),
        ("\\subsubsection", 3),
        ("\\paragraph", 4),
    ] {
        if let Some(remainder) = line.strip_prefix(command) {
            let tail = remainder.trim_start();
            if tail.starts_with('{') {
                return group_at(tail, 0).ok().map(|(title, _)| (level, title));
            }
        }
    }
    None
}

fn is_control(line: &str, name: &str) -> bool {
    let rest = line.trim_start().strip_prefix(&format!("\\{name}"));
    rest.is_some_and(|tail| {
        tail.chars()
            .next()
            .is_none_or(|next| !next.is_ascii_alphabetic())
    })
}

fn begin_env(line: &str) -> Option<String> {
    let tail = line.trim_start().strip_prefix("\\begin{")?;
    let end = tail.find('}')?;
    Some(tail[..end].to_owned())
}

fn collect_environment(
    lines: &[&str],
    start: usize,
    env: &str,
) -> Result<(String, usize), FormatError> {
    let begin = format!("\\begin{{{env}}}");
    let end = format!("\\end{{{env}}}");
    let mut nesting = 0usize;
    for index in start..lines.len() {
        let line = lines[index];
        let (begins, ends) = env::markers(line, &begin, &end);
        nesting += begins;
        if ends > 0 && line.trim() != end {
            return Err(error(
                "environment closing markers must be on their own line",
            ));
        }
        if ends > nesting {
            return Err(error(format!("unexpected \\end{{{env}}}")));
        }
        nesting -= ends;
        if nesting == 0 {
            return Ok((lines[start + 1..index].join("\n"), index));
        }
    }
    Err(error(format!(
        "unexpected end of input before \\end{{{env}}}"
    )))
}

fn parse_items(
    body: &str,
    state: &mut State,
    depth: usize,
) -> Result<Vec<Vec<Block>>, FormatError> {
    let mut items = Vec::new();
    let mut current = String::new();
    let mut found = false;
    for line in body.lines() {
        if let Some((_, rest)) = line.trim_start().split_once("\\item") {
            if found {
                items.push(parse_blocks(current.trim(), state, depth + 1)?);
            }
            found = true;
            current = rest.to_owned();
        } else if found {
            current.push('\n');
            current.push_str(line);
        }
    }
    if found {
        items.push(parse_blocks(current.trim(), state, depth + 1)?);
    }
    if !found {
        return Err(error("list environment contains no \\item"));
    }
    Ok(items)
}

fn extract_caption(body: &str) -> Result<Caption, FormatError> {
    if let Some(start) = body.find("\\caption") {
        let tail = body[start + 8..].trim_start();
        let (text, _) = group_at(tail, 0)?;
        let inlines = parse_inlines(
            &text,
            &mut State {
                ext: Extensions {
                    raw_tex: false,
                    macros: true,
                    auto_ids: true,
                    smart: true,
                },
                macros: BTreeMap::new(),
                expansions: 0,
                ids: IdentifierRegistry::default(),
            },
            0,
        )?;
        Ok(Caption {
            short: None,
            long: vec![Block::Plain(inlines)],
        })
    } else {
        Ok(Caption {
            short: None,
            long: Vec::new(),
        })
    }
}

fn parse_tabular(
    body: &str,
    caption: Caption,
    state: &mut State,
    depth: usize,
) -> Result<Table, FormatError> {
    let trimmed = body.trim_start();
    let content = if trimmed.starts_with('{') {
        let (_, used) = group_at(trimmed, 0)?;
        &trimmed[used..]
    } else {
        body
    };
    let mut lines = content
        .replace("\\hline", "")
        .replace("\\toprule", "")
        .replace("\\midrule", "")
        .replace("\\bottomrule", "");
    lines = lines.replace("\\\\", "\n");
    let mut rows = Vec::new();
    for line in lines.lines().filter(|line| !line.trim().is_empty()) {
        let mut cells = Vec::new();
        for cell in line.split('&') {
            let inlines = parse_inlines(cell.trim(), state, depth + 1)?;
            cells.push(Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: vec![Block::Plain(inlines)],
            });
        }
        rows.push(cells);
    }
    if rows.is_empty() {
        return Err(error("tabular environment has no rows"));
    }
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut rows {
        while row.len() < width {
            row.push(Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: vec![Block::Plain(Vec::new())],
            });
        }
    }
    Ok(Table {
        attr: Attr::empty(),
        caption,
        columns: (0..width)
            .map(|_| ColumnSpec {
                alignment: Alignment::Left,
                width: None,
            })
            .collect(),
        head: TableHead {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: rows
                .into_iter()
                .map(|cells| Row {
                    attr: Attr::empty(),
                    cells,
                })
                .collect(),
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    })
}

fn parse_inlines(
    source: &str,
    state: &mut State,
    depth: usize,
) -> Result<Vec<Inline>, FormatError> {
    if depth > MAX_NESTING {
        return Err(error(format!("inline nesting exceeds {MAX_NESTING}")));
    }
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut text = String::new();
    let mut i = 0usize;
    let flush = |out: &mut Vec<Inline>, text: &mut String| {
        if !text.is_empty() {
            if let Some(Inline::Str(previous)) = out.last_mut() {
                previous.push_str(text);
                text.clear();
            } else {
                out.push(Inline::Str(std::mem::take(text)));
            }
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if state.ext.smart && c == '`' && chars.get(i + 1) == Some(&'`') {
            let mut end = i + 2;
            while end + 1 < chars.len() && !(chars[end] == '\'' && chars[end + 1] == '\'') {
                end += 1;
            }
            if end + 1 < chars.len() {
                flush(&mut out, &mut text);
                let content: String = chars[i + 2..end].iter().collect();
                out.push(Inline::Quoted(
                    folio_core::model::QuoteType::DoubleQuote,
                    parse_inlines(&content, state, depth + 1)?,
                ));
                i = end + 2;
                continue;
            }
        }
        if c == '-' && chars.get(i + 1) == Some(&'-') {
            flush(&mut out, &mut text);
            if chars.get(i + 2) == Some(&'-') {
                out.push(Inline::Str("—".to_owned()));
                i += 3;
            } else {
                out.push(Inline::Str("–".to_owned()));
                i += 2;
            }
            continue;
        }
        if c == '%' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            while text.chars().last().is_some_and(char::is_whitespace) {
                text.pop();
            }
            if matches!(out.last(), Some(Inline::Space)) {
                out.pop();
            }
            continue;
        }
        if c == '$' {
            let display = chars.get(i + 1) == Some(&'$');
            let delimiter = if display { "$$" } else { "$" };
            let start = i + if display { 2 } else { 1 };
            let rest: String = chars[start..].iter().collect();
            let end = rest
                .find(delimiter)
                .ok_or_else(|| error("unterminated math delimiter"))?;
            flush(&mut out, &mut text);
            out.push(Inline::Math(
                if display {
                    MathType::DisplayMath
                } else {
                    MathType::InlineMath
                },
                rest[..end].to_owned(),
            ));
            i = start + rest[..end].chars().count() + delimiter.len();
            continue;
        }
        if c == '\\' {
            let next = chars
                .get(i + 1)
                .copied()
                .ok_or_else(|| error("trailing backslash in input"))?;
            if next == '(' || next == '[' {
                let closing = if next == '(' { ')' } else { ']' };
                let end = if i + 2 < chars.len().saturating_sub(1) {
                    (i + 2..chars.len() - 1)
                        .find(|index| chars[*index] == '\\' && chars[*index + 1] == closing)
                } else {
                    None
                }
                .ok_or_else(|| error("unterminated TeX math delimiter"))?;
                flush(&mut out, &mut text);
                let math: String = chars[i + 2..end].iter().collect();
                out.push(Inline::Math(
                    if next == '(' {
                        MathType::InlineMath
                    } else {
                        MathType::DisplayMath
                    },
                    math,
                ));
                i = end + 2;
                continue;
            }
            if !next.is_ascii_alphabetic() {
                if next == '\\' {
                    flush(&mut out, &mut text);
                    out.push(Inline::LineBreak);
                    i += 2;
                    while chars.get(i).is_some_and(|c| c.is_whitespace()) {
                        i += 1;
                    }
                    continue;
                }
                let escaped = match next {
                    '%' => Some('%'),
                    '&' => Some('&'),
                    '_' => Some('_'),
                    '#' => Some('#'),
                    '$' => Some('$'),
                    '{' => Some('{'),
                    '}' => Some('}'),
                    '\\' => Some('\\'),
                    ',' | ';' | ':' | '!' => Some(' '),
                    _ => None,
                };
                if let Some(ch) = escaped {
                    text.push(ch);
                    i += 2;
                    continue;
                }
            }
            let mut end = i + 1;
            while end < chars.len() && chars[end].is_ascii_alphabetic() {
                end += 1;
            }
            let name: String = chars[i + 1..end].iter().collect();
            if name.is_empty() {
                text.push(next);
                i += 2;
                continue;
            }
            flush(&mut out, &mut text);
            if let Some(mac) = state.macros.get(&name).cloned() {
                state.expansions += 1;
                if state.expansions > MAX_MACRO_EXPANSIONS {
                    return Err(error("user macro expansion quota exceeded"));
                }
                let mut cursor = end;
                let mut args = Vec::new();
                for _ in 0..mac.arguments {
                    while chars.get(cursor).is_some_and(|c| c.is_whitespace()) {
                        cursor += 1;
                    }
                    let group: String = chars.iter().skip(cursor).collect();
                    if !group.starts_with('{') {
                        return Err(error(format!("macro \\{name} requires an argument")));
                    }
                    let (arg, used) = group_at(&group, 0)?;
                    cursor += used;
                    args.push(arg);
                }
                let mut replacement = mac.replacement.clone();
                for (idx, arg) in args.iter().enumerate() {
                    replacement = replacement.replace(&format!("#{}", idx + 1), arg);
                }
                out.extend(parse_inlines(&replacement, state, depth + 1)?);
                i = cursor;
                continue;
            }
            let arg = if matches!(
                name.as_str(),
                "textbf"
                    | "bfseries"
                    | "emph"
                    | "textit"
                    | "texttt"
                    | "textsc"
                    | "textsf"
                    | "underline"
                    | "href"
                    | "url"
                    | "verb"
                    | "includegraphics"
            ) {
                if name == "verb" {
                    let delim = chars
                        .get(end)
                        .copied()
                        .ok_or_else(|| error("\\verb requires a delimiter"))?;
                    let finish = chars[end + 1..]
                        .iter()
                        .position(|c| *c == delim)
                        .map(|p| end + 1 + p)
                        .ok_or_else(|| error("unterminated \\verb literal"))?;
                    Some((
                        chars[end + 1..finish].iter().collect::<String>(),
                        finish + 1,
                    ))
                } else if name == "href" {
                    let tail: String = chars[end..].iter().collect();
                    let (url, used) = group_at(&tail, 0)?;
                    let after_url: String = tail.chars().skip(used).collect();
                    let (label, used2) = group_at(&after_url, 0)?;
                    Some((format!("\u{0}{url}\u{0}{label}"), end + used + used2))
                } else if name == "includegraphics" {
                    let mut cursor = end;
                    while chars.get(cursor).is_some_and(|c| c.is_whitespace()) {
                        cursor += 1;
                    }
                    if chars.get(cursor) == Some(&'[') {
                        cursor += chars[cursor..]
                            .iter()
                            .position(|c| *c == ']')
                            .ok_or_else(|| error("unterminated \\includegraphics options"))?
                            + 1;
                    }
                    let tail: String = chars[cursor..].iter().collect();
                    let (path, used) = group_at(&tail, 0)?;
                    Some((path, cursor + used))
                } else {
                    let tail: String = chars[end..].iter().collect();
                    let (value, used) = group_at(&tail, 0)?;
                    Some((value, end + used))
                }
            } else {
                None
            };
            if let Some((value, next_pos)) = arg {
                match name.as_str() {
                    "textbf" | "bfseries" => {
                        out.push(Inline::Strong(parse_inlines(&value, state, depth + 1)?))
                    }
                    "emph" | "textit" => {
                        out.push(Inline::Emph(parse_inlines(&value, state, depth + 1)?))
                    }
                    "texttt" | "verb" => out.push(Inline::Code(Attr::empty(), value)),
                    "textsc" => {
                        out.push(Inline::SmallCaps(parse_inlines(&value, state, depth + 1)?))
                    }
                    "textsf" => out.push(Inline::Span(
                        Attr {
                            identifier: String::new(),
                            classes: vec!["sans-serif".to_owned()],
                            key_values: Vec::new(),
                        },
                        parse_inlines(&value, state, depth + 1)?,
                    )),
                    "underline" => {
                        out.push(Inline::Underline(parse_inlines(&value, state, depth + 1)?))
                    }
                    "href" => {
                        let mut parts = value.split('\0');
                        let _ = parts.next();
                        let url = parts.next().unwrap_or("").to_owned();
                        let label = parts.next().unwrap_or("");
                        out.push(Inline::Link(
                            Attr::empty(),
                            parse_inlines(label, state, depth + 1)?,
                            folio_core::model::Target {
                                url,
                                title: String::new(),
                            },
                        ));
                    }
                    "url" => {
                        out.push(Inline::Link(
                            Attr::empty(),
                            vec![Inline::Str(value.clone())],
                            folio_core::model::Target {
                                url: value,
                                title: String::new(),
                            },
                        ));
                    }
                    "includegraphics" => {
                        out.push(Inline::Image(
                            Attr::empty(),
                            vec![Inline::Str("image".to_owned())],
                            folio_core::model::Target {
                                url: value,
                                title: String::new(),
                            },
                        ));
                    }
                    _ => {}
                }
                i = next_pos;
                continue;
            }
            if state.ext.raw_tex {
                let mut raw = format!("\\{name}");
                let mut consumed = end;
                if chars.get(consumed) == Some(&'{') {
                    let tail: String = chars[consumed..].iter().collect();
                    let (group, used) = group_at(&tail, 0)?;
                    raw.push('{');
                    raw.push_str(&group);
                    raw.push('}');
                    consumed += used;
                }
                out.push(Inline::RawInline("latex".to_owned(), raw));
                i = consumed;
            } else {
                i = end;
                while chars.get(i) == Some(&'{') {
                    let tail: String = chars[i..].iter().collect();
                    let (_, used) = group_at(&tail, 0)?;
                    i += used;
                }
            }
            continue;
        }
        if c == '\'' && chars.get(i + 1) == Some(&'\'') {
            text.push('”');
            i += 2;
            continue;
        }
        if c == '\'' && i > 0 && chars.get(i + 1).is_some_and(|next| next.is_alphanumeric()) {
            text.push('’');
            i += 1;
            continue;
        }
        if c == '\n' {
            while text.chars().last().is_some_and(char::is_whitespace) {
                text.pop();
            }
            flush(&mut out, &mut text);
            if matches!(out.last(), Some(Inline::Space)) {
                out.pop();
            }
            if !matches!(out.last(), Some(Inline::SoftBreak)) {
                out.push(Inline::SoftBreak);
            }
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            flush(&mut out, &mut text);
            if !matches!(out.last(), Some(Inline::Space)) {
                out.push(Inline::Space);
            }
            i += 1;
            continue;
        }
        text.push(c);
        i += 1;
    }
    flush(&mut out, &mut text);
    Ok(out)
}
