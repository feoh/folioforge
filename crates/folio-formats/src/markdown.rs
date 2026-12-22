//! Pandoc-flavored Markdown reader. Block parsing retains deferred definitions;
//! the inline pass resolves them after the complete document has been parsed.
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, ListAttributes,
    ListNumberDelimiter, ListNumberStyle, MetaValue, Row, Table, TableBody, TableFoot, TableHead,
};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::OnceLock;

const DEFAULT_MAX_DEPTH: usize = 512;
const IMPLEMENTED_EXTENSIONS: &[&str] = &[
    "all_symbols_escapable",
    "autolink_bare_uris",
    "auto_identifiers",
    "backtick_code_blocks",
    "blank_before_blockquote",
    "blank_before_header",
    "bracketed_spans",
    "citations",
    "definition_lists",
    "escaped_line_breaks",
    "example_lists",
    "fancy_lists",
    "fenced_code_attributes",
    "fenced_code_blocks",
    "fenced_divs",
    "footnotes",
    "gfm_auto_identifiers",
    "four_space_rule",
    "grid_tables",
    "hard_line_breaks",
    "header_attributes",
    "ignore_line_breaks",
    "implicit_figures",
    "implicit_header_references",
    "inline_code_attributes",
    "inline_notes",
    "intraword_underscores",
    "line_blocks",
    "link_attributes",
    "lists_without_preceding_blankline",
    "mark",
    "markdown_in_html_blocks",
    "multiline_tables",
    "native_divs",
    "native_spans",
    "pandoc_title_block",
    "pipe_tables",
    "raw_html",
    "raw_tex",
    "shortcut_reference_links",
    "simple_tables",
    "smart",
    "space_in_atx_header",
    "startnum",
    "strikeout",
    "subscript",
    "superscript",
    "table_attributes",
    "table_captions",
    "task_lists",
    "tex_math_dollars",
    "tex_math_double_backslash",
    "yaml_metadata_block",
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarkdownError {
    pub line: usize,
    pub message: String,
}
impl fmt::Display for MarkdownError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            f.write_str(&self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}
impl std::error::Error for MarkdownError {}

#[derive(Clone, Debug, PartialEq)]
pub struct LinkDefinition {
    pub label: String,
    pub target: folio_core::model::Target,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FootnoteDefinition {
    pub label: String,
    pub blocks: Vec<Block>,
    pub line: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeferredDefinitions {
    pub links: BTreeMap<String, LinkDefinition>,
    pub footnotes: BTreeMap<String, FootnoteDefinition>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedMarkdown {
    pub document: Document,
    pub deferred: DeferredDefinitions,
    pub warnings: Vec<MarkdownWarning>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarkdownWarning {
    pub line: usize,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct MarkdownOptions {
    extensions: HashMap<String, bool>,
    pub max_depth: usize,
    /// Pandoc's default reader line width, used by grid-table column widths.
    pub columns: usize,
    /// Tab stop used for indentation and code-block content normalization.
    pub tab_stop: usize,
    markdown_bare_bullet_continuations: bool,
}

fn pinned_format_inventory() -> &'static serde_json::Value {
    static INVENTORY: OnceLock<serde_json::Value> = OnceLock::new();
    INVENTORY.get_or_init(|| {
        serde_json::from_str(include_str!("../../../compat/3.14/manifest.json"))
            .expect("the checked-in Pandoc compatibility inventory is valid JSON")
    })
}

impl Default for MarkdownOptions {
    fn default() -> Self {
        Self::for_format("markdown").expect("pinned Markdown profile exists")
    }
}

impl MarkdownOptions {
    /// Construct the format-specific defaults recorded in the pinned Pandoc inventory.
    pub fn for_format(format: &str) -> Result<Self, MarkdownError> {
        if !matches!(
            format,
            "markdown"
                | "markdown_strict"
                | "markdown_mmd"
                | "markdown_phpextra"
                | "markdown_github"
                | "commonmark"
                | "commonmark_x"
                | "gfm"
                | "ipynb"
        ) {
            return Err(MarkdownError {
                line: 0,
                message: format!("unknown Markdown reader profile {format:?}"),
            });
        }
        let manifest = pinned_format_inventory();
        let readers = manifest
            .get("readers")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| MarkdownError {
                line: 0,
                message: "pinned format inventory has no reader list".into(),
            })?;
        let reader = readers
            .iter()
            .find(|reader| reader.get("name").and_then(serde_json::Value::as_str) == Some(format))
            .ok_or_else(|| MarkdownError {
                line: 0,
                message: format!("unknown Markdown reader profile {format:?}"),
            })?;
        let profile = reader
            .get("extensions")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| MarkdownError {
                line: 0,
                message: format!("pinned profile {format:?} has no extension list"),
            })?;
        let extensions = profile
            .iter()
            .map(|extension| {
                let name = extension
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| MarkdownError {
                        line: 0,
                        message: format!("pinned profile {format:?} has an invalid extension"),
                    })?;
                let enabled = extension
                    .get("enabled")
                    .and_then(serde_json::Value::as_bool)
                    .ok_or_else(|| MarkdownError {
                        line: 0,
                        message: format!(
                            "pinned profile {format:?} has an invalid extension state"
                        ),
                    })?;
                Ok((name.to_owned(), enabled))
            })
            .collect::<Result<HashMap<_, _>, MarkdownError>>()?;
        Ok(Self {
            extensions,
            max_depth: DEFAULT_MAX_DEPTH,
            columns: 72,
            tab_stop: 4,
            markdown_bare_bullet_continuations: format == "markdown"
                || format.starts_with("markdown_"),
        })
    }

    /// Construct the signed extension defaults for a Pandoc Markdown writer profile.
    pub fn for_writer_format(format: &str) -> Result<Self, MarkdownError> {
        if !matches!(
            format,
            "markdown"
                | "markdown_strict"
                | "markdown_mmd"
                | "markdown_phpextra"
                | "markdown_github"
        ) {
            return Err(MarkdownError {
                line: 0,
                message: format!("unknown Markdown writer profile {format:?}"),
            });
        }
        let writers = pinned_format_inventory()
            .get("writers")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| MarkdownError {
                line: 0,
                message: "pinned format inventory has no writer list".into(),
            })?;
        let writer = writers
            .iter()
            .find(|writer| writer.get("name").and_then(serde_json::Value::as_str) == Some(format))
            .ok_or_else(|| MarkdownError {
                line: 0,
                message: format!("unknown Markdown writer profile {format:?}"),
            })?;
        let profile = writer
            .get("extensions")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| MarkdownError {
                line: 0,
                message: format!("pinned writer profile {format:?} has no extension list"),
            })?;
        let extensions = profile
            .iter()
            .map(|extension| {
                let name = extension
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| MarkdownError {
                        line: 0,
                        message: format!(
                            "pinned writer profile {format:?} has an invalid extension"
                        ),
                    })?;
                let enabled = extension
                    .get("enabled")
                    .and_then(serde_json::Value::as_bool)
                    .ok_or_else(|| MarkdownError {
                        line: 0,
                        message: format!(
                            "pinned writer profile {format:?} has an invalid extension state"
                        ),
                    })?;
                Ok((name.to_owned(), enabled))
            })
            .collect::<Result<HashMap<_, _>, MarkdownError>>()?;
        Ok(Self {
            extensions,
            max_depth: DEFAULT_MAX_DEPTH,
            columns: 72,
            tab_stop: 4,
            markdown_bare_bullet_continuations: false,
        })
    }

    pub fn supports_extension(&self, name: &str) -> bool {
        self.extensions.contains_key(name) && IMPLEMENTED_EXTENSIONS.contains(&name)
    }

    /// Apply Pandoc-style ordered `+extension` / `-extension` overrides.
    pub fn apply_overrides(
        mut self,
        overrides: &[crate::registry::ExtensionOverride],
    ) -> Result<Self, MarkdownError> {
        for override_ in overrides {
            if !self.supports_extension(&override_.name) {
                return Err(MarkdownError {
                    line: 0,
                    message: format!(
                        "unknown or unimplemented Markdown extension {:?}",
                        override_.name
                    ),
                });
            }
            *self
                .extensions
                .get_mut(&override_.name)
                .expect("supported extension is present in the format profile") = override_.enabled;
        }
        Ok(self)
    }

    pub fn extension_enabled(&self, name: &str) -> bool {
        self.extensions.get(name).copied().unwrap_or(false)
    }

    pub fn set_extension(&mut self, name: &str, enabled: bool) -> Result<(), MarkdownError> {
        if !self.supports_extension(name) {
            return Err(MarkdownError {
                line: 0,
                message: format!("unknown or unimplemented Markdown extension {name:?}"),
            });
        }
        *self
            .extensions
            .get_mut(name)
            .expect("supported extension is present in the format profile") = enabled;
        Ok(())
    }
}

pub fn parse(source: &str, options: &MarkdownOptions) -> Result<ParsedMarkdown, MarkdownError> {
    if options.tab_stop == 0 {
        return Err(MarkdownError {
            line: 0,
            message: "tab stop must be greater than zero".into(),
        });
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let lines: Vec<&str> = source.lines().collect();
    let mut parser = Parser {
        lines,
        options,
        deferred: DeferredDefinitions::default(),
        metadata: BTreeMap::new(),
        warnings: Vec::new(),
    };
    let mut start = 0;
    let yaml_fence_at_start = parser
        .lines
        .first()
        .is_some_and(|line| line.trim() == "---");
    if options.extension_enabled("yaml_metadata_block") && yaml_fence_at_start {
        // A leading `---` only opens a metadata block when a closing
        // `---`/`...` fence exists; otherwise it is a thematic break and the
        // document parses from the top (matching the reference).
        if let Some(next) = parser.parse_yaml_metadata()? {
            start = next;
        }
    }
    if options.extension_enabled("pandoc_title_block") {
        start = parser.parse_pandoc_title_block(start);
    }
    let blocks = if !options.extension_enabled("yaml_metadata_block") && yaml_fence_at_start {
        if let Some(close) = (1..parser.lines.len())
            .find(|index| parser.lines[*index].trim() == "---")
            .filter(|close| {
                parser.lines[1..*close]
                    .iter()
                    .filter(|line| line.contains(':'))
                    .count()
                    > 1
            })
        {
            let mut blocks = vec![Block::HorizontalRule];
            let raw_front_matter = parser.lines[1..=close]
                .iter()
                .map(|line| line.trim_start())
                .collect::<Vec<_>>()
                .join("\n");
            blocks.push(Block::Para(plain_inlines(&raw_front_matter)));
            blocks.extend(parser.parse_blocks(close + 1, parser.lines.len(), 0, false)?);
            blocks
        } else {
            parser.parse_blocks(start, parser.lines.len(), 0, false)?
        }
    } else {
        parser.parse_blocks(start, parser.lines.len(), 0, false)?
    };
    let mut document = Document::empty();
    document.api_version = vec![1, 23, 1, 2];
    document.metadata = parser.metadata;
    document.blocks = blocks;
    let deferred = parser.deferred;
    let warnings = parser.warnings;
    super::markdown_inline::resolve_document(&mut document, options, &deferred)?;
    Ok(ParsedMarkdown {
        document,
        deferred,
        warnings,
    })
}

struct Parser<'a, 'o> {
    lines: Vec<&'a str>,
    options: &'o MarkdownOptions,
    deferred: DeferredDefinitions,
    metadata: BTreeMap<String, MetaValue>,
    warnings: Vec<MarkdownWarning>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ListMarker {
    indent: usize,
    ordered: bool,
    start: i64,
    style: ListNumberStyle,
    delimiter: ListNumberDelimiter,
    marker_width: usize,
}

struct MultilineTableBounds {
    separator: usize,
    bottom: usize,
    columns: Vec<(usize, usize)>,
}

impl Parser<'_, '_> {
    fn parse_yaml_off_table_fallback(&self, start: usize, end: usize) -> Option<(Table, usize)> {
        let closing = (start + 1..end).find(|line| self.lines[*line].trim() == "---")?;
        Some((
            single_column_fallback_table(&self.lines[start + 1..closing], Alignment::Default),
            closing + 1,
        ))
    }

    fn parse_pandoc_title_block(&mut self, start: usize) -> usize {
        if !self
            .lines
            .get(start)
            .is_some_and(|line| line.starts_with("% "))
        {
            return start;
        }
        let mut cursor = start;
        let mut fields = Vec::new();
        while cursor < self.lines.len() && fields.len() < 3 {
            let Some(value) = self.lines[cursor].strip_prefix("% ") else {
                break;
            };
            fields.push(value.trim());
            cursor += 1;
        }
        if let Some(title) = fields.first() {
            self.metadata
                .insert("title".into(), MetaValue::Inlines(plain_inlines(title)));
        }
        if let Some(authors) = fields.get(1) {
            self.metadata.insert(
                "author".into(),
                MetaValue::List(
                    authors
                        .split(';')
                        .map(|author| MetaValue::Inlines(plain_inlines(author.trim())))
                        .collect(),
                ),
            );
        }
        if let Some(date) = fields.get(2) {
            self.metadata
                .insert("date".into(), MetaValue::Inlines(plain_inlines(date)));
        }
        cursor
    }

    fn parse_yaml_metadata(&mut self) -> Result<Option<usize>, MarkdownError> {
        // Scan for the closing fence before consuming any content. Without a
        // closing `---`/`...` the opening `---` is not a metadata block at all,
        // so report `None` and let the ordinary block parser render it as a
        // thematic break (the reference implementation does the same).
        let mut closing = 1;
        while closing < self.lines.len() && !matches!(self.lines[closing].trim(), "---" | "...") {
            closing += 1;
        }
        if closing == self.lines.len() {
            return Ok(None);
        }
        let mut end = 1;
        while end < closing {
            let line = self.lines[end];
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                end += 1;
                continue;
            }
            let Some((key, value)) = line.split_once(':') else {
                return Err(MarkdownError {
                    line: end + 1,
                    message: "expected `key: value` in YAML metadata block".into(),
                });
            };
            let key = key.trim();
            if key.is_empty() {
                return Err(MarkdownError {
                    line: end + 1,
                    message: "metadata key must not be empty".into(),
                });
            }
            let scalar = value.trim();
            if let Some(collection) = unterminated_yaml_flow_collection(scalar) {
                return Err(MarkdownError {
                    line: end + 1,
                    message: format!("unterminated flow {collection}"),
                });
            }
            if scalar.is_empty() {
                let mut items = Vec::new();
                let mut next = end + 1;
                while next < closing {
                    let item = self.lines[next].trim();
                    if item.is_empty() {
                        next += 1;
                        continue;
                    }
                    let Some(value) = item.strip_prefix("- ") else {
                        break;
                    };
                    items.push(MetaValue::Inlines(plain_inlines(&yaml_scalar(
                        value.trim(),
                    ))));
                    next += 1;
                }
                if !items.is_empty() || (next < closing && self.lines[next].trim() == "-") {
                    self.metadata.insert(key.to_owned(), MetaValue::List(items));
                    end = next;
                    continue;
                }
            }
            let parsed = match scalar {
                "true" => MetaValue::Bool(true),
                "false" => MetaValue::Bool(false),
                _ => MetaValue::Inlines(plain_inlines(&yaml_scalar(scalar))),
            };
            self.metadata.insert(key.to_owned(), parsed);
            end += 1;
        }
        Ok(Some(closing + 1))
    }

    fn parse_blocks(
        &mut self,
        start: usize,
        end: usize,
        depth: usize,
        tight_list_item: bool,
    ) -> Result<Vec<Block>, MarkdownError> {
        if depth > self.options.max_depth {
            return Err(MarkdownError {
                line: start.saturating_add(1),
                message: format!("block nesting limit {} exceeded", self.options.max_depth),
            });
        }
        let mut blocks = Vec::new();
        let mut cursor = start;
        while cursor < end {
            if self.lines[cursor].trim().is_empty() {
                cursor += 1;
                continue;
            }
            if cursor == start
                && start == 0
                && !self.options.extension_enabled("yaml_metadata_block")
                && self.lines[cursor].trim() == "---"
                && let Some((table, next)) = self.parse_yaml_off_table_fallback(cursor, end)
            {
                blocks.push(Block::Table(Box::new(table)));
                cursor = next;
                continue;
            }
            if let Some((label, target)) = parse_link_definition(
                self.lines[cursor],
                !self.options.extension_enabled("footnotes"),
            ) {
                let line = cursor + 1;
                let key = normalize_label(&label);
                let warning_label = label.clone();
                if self
                    .deferred
                    .links
                    .insert(
                        key.clone(),
                        LinkDefinition {
                            label,
                            target,
                            line,
                        },
                    )
                    .is_some()
                {
                    self.warnings.push(MarkdownWarning {
                        line,
                        message: format!(
                            "Duplicate link reference '[{warning_label}]' at line {line} column 1"
                        ),
                    });
                }
                cursor += 1;
                continue;
            }
            if self.options.extension_enabled("footnotes")
                && let Some((label, first)) = parse_footnote_definition(self.lines[cursor])
            {
                let line = cursor + 1;
                cursor += 1;
                let mut content = vec![first];
                while cursor < end {
                    let next = self.lines[cursor];
                    if indented_code(next, self.options.tab_stop) {
                        content.push(strip_indent(next, self.options.tab_stop));
                        cursor += 1;
                    } else if next.trim().is_empty()
                        && cursor + 1 < end
                        && indented_code(self.lines[cursor + 1], self.options.tab_stop)
                    {
                        content.push("");
                        cursor += 1;
                    } else {
                        break;
                    }
                }
                let blocks = self.parse_owned_lines(&content, depth + 1, false)?;
                let key = normalize_label(&label);
                let warning_label = label.clone();
                if self
                    .deferred
                    .footnotes
                    .insert(
                        key.clone(),
                        FootnoteDefinition {
                            label,
                            blocks,
                            line,
                        },
                    )
                    .is_some()
                {
                    self.warnings.push(MarkdownWarning {
                        line,
                        message: format!(
                            "Duplicate footnote reference '[^{warning_label}]' at line {line} column 1"
                        ),
                    });
                }
                continue;
            }
            let atx = atx_heading(
                self.lines[cursor],
                self.options.extension_enabled("space_in_atx_header"),
            );
            let quote = leading_spaces(self.lines[cursor]) <= 3
                && self.lines[cursor].trim_start().starts_with('>');
            // Pandoc recognizes a setext underline before an ATX or quote
            // marker. The marker is literal text in the resulting heading.
            if (atx.is_some() || quote)
                && let Some(heading) = self.setext_heading(cursor, end)
            {
                blocks.push(heading);
                cursor += 2;
                continue;
            }
            // `blank_before_header` only restricts interruption of an open
            // paragraph (see `is_block_start`), not a new block here.
            if let Some((level, body)) = atx {
                let (body, attr) = if self.options.extension_enabled("header_attributes") {
                    split_trailing_attr(body)
                } else {
                    (body, Attr::empty())
                };
                let inlines = plain_inlines(body.trim());
                blocks.push(Block::Header(level, attr, inlines));
                cursor += 1;
                continue;
            }
            if let Some((fence_char, fence_len, info)) = fence_open(self.lines[cursor])
                && code_fence_enabled(self.options, fence_char)
                && fence_char == '`'
                && !self.options.extension_enabled("fenced_code_attributes")
                && info.contains('{')
            {
                let mut inline_code = Vec::new();
                cursor += 1;
                while cursor < end && !fence_close(self.lines[cursor], fence_char, fence_len) {
                    inline_code.push(self.lines[cursor].trim());
                    cursor += 1;
                }
                if cursor < end {
                    cursor += 1;
                }
                let body = inline_code.join(" ");
                let text = if body.is_empty() {
                    info.trim().to_owned()
                } else {
                    format!("{} {body}", info.trim())
                };
                blocks.push(Block::Para(vec![Inline::Code(Attr::empty(), text)]));
                continue;
            }
            if let Some((fence_char, fence_len, info)) = fence_open(self.lines[cursor])
                && code_fence_enabled(self.options, fence_char)
            {
                let (attr, code_class) = if self.options.extension_enabled("fenced_code_attributes")
                {
                    fence_attributes(info)
                } else {
                    (
                        Attr::empty(),
                        info.split_whitespace()
                            .next()
                            .unwrap_or_default()
                            .to_owned(),
                    )
                };
                let mut code = Vec::new();
                cursor += 1;
                while cursor < end && !fence_close(self.lines[cursor], fence_char, fence_len) {
                    code.push(self.lines[cursor]);
                    cursor += 1;
                }
                if cursor < end {
                    cursor += 1;
                }
                let mut attr = attr;
                if !code_class.is_empty() && !attr.classes.iter().any(|class| class == &code_class)
                {
                    attr.classes.insert(0, code_class);
                }
                let text = code.join("\n");
                blocks.push(Block::CodeBlock(attr, text));
                continue;
            }
            if self.options.extension_enabled("fenced_divs")
                && let Some((fence_len, attr)) = div_open(self.lines[cursor])
            {
                let open_line = cursor;
                cursor += 1;
                let content_start = cursor;
                let mut nested = 0usize;
                while cursor < end {
                    if div_open(self.lines[cursor]).is_some() {
                        nested += 1;
                    } else if div_close(self.lines[cursor], fence_len) {
                        if nested == 0 {
                            break;
                        }
                        nested -= 1;
                    }
                    cursor += 1;
                }
                let content_end = cursor;
                if cursor < end {
                    cursor += 1;
                }
                let inner = self
                    .parse_blocks(content_start, content_end, depth + 1, false)
                    .map_err(|mut error| {
                        if error.line == 0 {
                            error.line = open_line + 1;
                        }
                        error
                    })?;
                blocks.push(Block::Div(attr, inner));
                continue;
            }
            // A block quote always starts a fresh block at a block boundary; the
            // `blank_before_blockquote` extension only controls whether a quote may
            // *interrupt a paragraph*, which `is_block_start` enforces in
            // `parse_paragraph`. Requiring a blank line here wrongly swallowed
            // quotes that followed a heading or other completed block.
            if quote {
                let quote_start = cursor;
                let mut quoted = Vec::new();
                while cursor < end {
                    let line = self.lines[cursor];
                    if let Some(stripped) = line.trim_start().strip_prefix('>') {
                        quoted.push(stripped.strip_prefix(' ').unwrap_or(stripped));
                    } else if !line.trim().is_empty()
                        && !lazy_continuation_starts_block(line, self.options)
                    {
                        quoted.push(line);
                    } else {
                        // A blank without a quote marker ends this quote. Use
                        // a line containing `>` for a blank within the quote.
                        break;
                    }
                    cursor += 1;
                }
                let inner =
                    self.parse_owned_lines(&quoted, depth + 1, false)
                        .map_err(|mut error| {
                            if error.line == 0 {
                                error.line = quote_start + 1;
                            }
                            error
                        })?;
                blocks.push(Block::BlockQuote(inner));
                continue;
            }
            // As with block quotes, a list marker always opens a list at a block
            // boundary; `lists_without_preceding_blankline` only governs whether a
            // list may interrupt a paragraph (handled by `is_block_start`). The old
            // blank-line requirement here turned `# Heading\n- item` into a heading
            // followed by a paragraph instead of a list.
            if let Some(marker) = list_marker(self.lines[cursor], self.options)
                && (depth > 0 || marker.indent <= 3)
            {
                let (list, next) = self.parse_list(cursor, end, depth, marker)?;
                blocks.push(list);
                cursor = next;
                continue;
            }
            if !self.options.extension_enabled("grid_tables")
                && grid_separator(self.lines[cursor]).is_some()
                && let Ok((_, next)) = self.parse_grid_table(cursor, end)
            {
                let text = self.lines[cursor..next]
                    .iter()
                    .map(|line| line.trim())
                    .collect::<Vec<_>>()
                    .join("\n");
                blocks.push(Block::Para(plain_inlines(&text)));
                cursor = next;
                continue;
            }
            if self.options.extension_enabled("grid_tables")
                && grid_separator(self.lines[cursor]).is_some()
            {
                let (mut table, next) = self.parse_grid_table(cursor, end)?;
                self.attach_table_caption(&mut table, &mut blocks);
                blocks.push(Block::Table(Box::new(table)));
                cursor = next;
                continue;
            }
            if self.options.extension_enabled("multiline_tables")
                && let Some((mut table, next)) = self.parse_multiline_table(cursor, end)
            {
                self.attach_table_caption(&mut table, &mut blocks);
                blocks.push(Block::Table(Box::new(table)));
                cursor = next;
                continue;
            }
            if !self.options.extension_enabled("multiline_tables")
                && self.lines[cursor].trim() != "---"
                && let Some(bounds) = multiline_table_bounds(&self.lines, cursor, end)
            {
                let header = self.lines[cursor + 1..bounds.separator]
                    .iter()
                    .map(|line| line.trim())
                    .collect::<Vec<_>>()
                    .join(" ");
                let table = single_column_fallback_table(&[header.as_str()], Alignment::Center);
                blocks.push(Block::Table(Box::new(table)));
                cursor = bounds.separator + 1;
                continue;
            }
            if !self.options.extension_enabled("simple_tables")
                && cursor + 1 < end
                && simple_table_columns(self.lines[cursor + 1]).is_some()
                && let Ok((_, next)) = self.parse_simple_table(cursor, end)
            {
                let text = self.lines[cursor..next]
                    .iter()
                    .map(|line| line.trim())
                    .collect::<Vec<_>>()
                    .join("\n");
                blocks.push(Block::Para(plain_inlines(&text)));
                cursor = next;
                continue;
            }
            if self.options.extension_enabled("simple_tables")
                && cursor + 1 < end
                && simple_table_columns(self.lines[cursor + 1]).is_some()
            {
                let (mut table, next) = self.parse_simple_table(cursor, end)?;
                self.attach_table_caption(&mut table, &mut blocks);
                blocks.push(Block::Table(Box::new(table)));
                cursor = next;
                continue;
            }
            if let Some((header, divider)) = self.pipe_table_start(cursor, end) {
                let (mut table, next) = self.parse_pipe_table(header, divider, cursor, end)?;
                self.attach_table_caption(&mut table, &mut blocks);
                let next = self.attach_trailing_pipe_table_caption(&mut table, next, end);
                blocks.push(Block::Table(Box::new(table)));
                cursor = next;
                continue;
            }
            if let Some(heading) = self.setext_heading(cursor, end) {
                blocks.push(heading);
                cursor += 2;
                continue;
            }
            if is_thematic_break(self.lines[cursor]) {
                blocks.push(Block::HorizontalRule);
                cursor += 1;
                continue;
            }
            if line_block_start(&self.lines, cursor, end, self.options) {
                let mut lines = Vec::new();
                while cursor < end && line_block_start(&self.lines, cursor, end, self.options) {
                    lines.push(plain_inlines(
                        self.lines[cursor]
                            .trim_start()
                            .trim_start_matches('|')
                            .trim(),
                    ));
                    cursor += 1;
                }
                blocks.push(Block::LineBlock(lines));
                continue;
            }
            if indented_code(self.lines[cursor], self.options.tab_stop) {
                let mut code = Vec::new();
                while cursor < end
                    && (self.lines[cursor].trim().is_empty()
                        || indented_code(self.lines[cursor], self.options.tab_stop))
                {
                    code.push(if self.lines[cursor].trim().is_empty() {
                        ""
                    } else {
                        strip_indent(self.lines[cursor], self.options.tab_stop)
                    });
                    cursor += 1;
                }
                while code.last().is_some_and(|line| line.is_empty()) {
                    code.pop();
                }
                let text = code.join("\n");
                blocks.push(Block::CodeBlock(Attr::empty(), text));
                continue;
            }
            if self.options.extension_enabled("native_divs")
                && let Some(attr) = html_div_open(self.lines[cursor])
            {
                let open_line = cursor;
                let mut end_div = cursor + 1;
                let mut nested = 0usize;
                while end_div < end {
                    if html_div_open(self.lines[end_div]).is_some() {
                        nested += 1;
                    } else if html_div_close(self.lines[end_div]) {
                        if nested == 0 {
                            break;
                        }
                        nested -= 1;
                    }
                    end_div += 1;
                }
                if end_div < end {
                    let inner = self
                        .parse_blocks(cursor + 1, end_div, depth + 1, false)
                        .map_err(|mut error| {
                            if error.line == 0 {
                                error.line = open_line + 1;
                            }
                            error
                        })?;
                    blocks.push(Block::Div(attr, inner));
                    cursor = end_div + 1;
                    continue;
                }
            }
            if self.options.extension_enabled("raw_html")
                && !self.options.extension_enabled("native_divs")
                && self.options.extension_enabled("markdown_in_html_blocks")
                && html_div_open(self.lines[cursor]).is_some()
            {
                let opening = cursor;
                let mut closing = cursor + 1;
                let mut nested = 0usize;
                while closing < end {
                    if html_div_open(self.lines[closing]).is_some() {
                        nested += 1;
                    } else if html_div_close(self.lines[closing]) {
                        if nested == 0 {
                            break;
                        }
                        nested -= 1;
                    }
                    closing += 1;
                }
                if closing < end {
                    blocks.push(Block::RawBlock(
                        "html".into(),
                        self.lines[opening].to_owned(),
                    ));
                    let mut inner = self
                        .parse_blocks(opening + 1, closing, depth + 1, false)
                        .map_err(|mut error| {
                            if error.line == 0 {
                                error.line = opening + 1;
                            }
                            error
                        })?;
                    if let Some(block) = inner.last_mut()
                        && let Block::Para(inlines) = block
                    {
                        let inlines = std::mem::take(inlines);
                        *block = Block::Plain(inlines);
                    }
                    blocks.extend(inner);
                    blocks.push(Block::RawBlock(
                        "html".into(),
                        self.lines[closing].to_owned(),
                    ));
                    cursor = closing + 1;
                    continue;
                }
            }
            if self.options.extension_enabled("raw_html")
                && self.options.extension_enabled("markdown_in_html_blocks")
                && let Some((opening, inner_text, closing)) =
                    html_inline_container(self.lines[cursor])
            {
                blocks.push(Block::RawBlock("html".into(), opening));
                let mut inner = self.parse_owned_lines(&[inner_text.as_str()], depth + 1, false)?;
                if let Some(Block::Para(inlines)) = inner.first_mut() {
                    let inlines = std::mem::take(inlines);
                    inner[0] = Block::Plain(inlines);
                }
                blocks.extend(inner);
                blocks.push(Block::RawBlock("html".into(), closing));
                cursor += 1;
                continue;
            }
            if self.options.extension_enabled("raw_html") && html_block_start(self.lines[cursor]) {
                let mut raw = Vec::new();
                while cursor < end && !self.lines[cursor].trim().is_empty() {
                    raw.push(self.lines[cursor]);
                    cursor += 1;
                }
                let text = raw.join("\n");
                blocks.push(Block::RawBlock("html".into(), text));
                continue;
            }
            if self.options.extension_enabled("raw_tex") && raw_tex_block_start(self.lines[cursor])
            {
                let mut raw = Vec::new();
                while cursor < end && !self.lines[cursor].trim().is_empty() {
                    raw.push(self.lines[cursor]);
                    cursor += 1;
                }
                let text = raw.join("\n");
                blocks.push(Block::RawBlock("tex".into(), text));
                continue;
            }
            if self.options.extension_enabled("definition_lists")
                && cursor + 1 < end
                && is_definition(self.lines[cursor + 1])
            {
                let mut entries = Vec::new();
                loop {
                    let term = plain_inlines(self.lines[cursor].trim());
                    cursor += 1;
                    let mut definitions = Vec::new();
                    while cursor < end && is_definition(self.lines[cursor]) {
                        let mut content = vec![definition_content(self.lines[cursor])];
                        cursor += 1;
                        while cursor < end
                            && !self.lines[cursor].trim().is_empty()
                            && !is_definition(self.lines[cursor])
                        {
                            content.push(self.lines[cursor].trim());
                            cursor += 1;
                        }
                        definitions.push(self.parse_owned_lines(&content, depth + 1, true)?);
                        if cursor < end && self.lines[cursor].trim().is_empty() {
                            let mut next_definition = cursor;
                            while next_definition < end
                                && self.lines[next_definition].trim().is_empty()
                            {
                                next_definition += 1;
                            }
                            if next_definition < end && is_definition(self.lines[next_definition]) {
                                cursor = next_definition;
                            } else {
                                break;
                            }
                        }
                    }
                    entries.push((term, definitions));
                    let mut next_term = cursor;
                    while next_term < end && self.lines[next_term].trim().is_empty() {
                        next_term += 1;
                    }
                    if next_term + 1 < end && is_definition(self.lines[next_term + 1]) {
                        cursor = next_term;
                    } else {
                        cursor = next_term;
                        break;
                    }
                }
                blocks.push(Block::DefinitionList(entries));
                continue;
            }
            let (paragraph, next) = self.parse_paragraph(cursor, end, depth)?;
            let inlines = plain_inlines(&paragraph);
            blocks.push(if tight_list_item {
                Block::Plain(inlines)
            } else {
                Block::Para(inlines)
            });
            cursor = next;
        }
        Ok(blocks)
    }

    fn setext_heading(&self, cursor: usize, end: usize) -> Option<Block> {
        if cursor + 1 >= end || !is_setext(self.lines[cursor + 1]) {
            return None;
        }
        let level = if self.lines[cursor + 1].trim_start().starts_with('=') {
            1
        } else {
            2
        };
        let text = self.lines[cursor].trim();
        let (body, attr) = if self.options.extension_enabled("header_attributes") {
            split_trailing_attr(text)
        } else {
            (text, Attr::empty())
        };
        Some(Block::Header(level, attr, plain_inlines(body)))
    }

    fn parse_list(
        &mut self,
        start: usize,
        end: usize,
        depth: usize,
        first: ListMarker,
    ) -> Result<(Block, usize), MarkdownError> {
        let mut cursor = start;
        let mut items: Vec<Vec<&str>> = Vec::new();
        let mut loose = false;
        while cursor < end {
            let Some(marker) = list_marker(self.lines[cursor], self.options) else {
                break;
            };
            if !same_list(first, marker) {
                break;
            }
            let line = self.lines[cursor];
            let content_offset = marker.indent + marker.marker_width;
            let content = line.get(content_offset..).unwrap_or_default();
            let mut item = vec![content];
            cursor += 1;
            if content.is_empty() && !self.options.markdown_bare_bullet_continuations {
                items.push(item);
                continue;
            }
            loop {
                if cursor >= end {
                    break;
                }
                if let Some(next) = list_marker(self.lines[cursor], self.options)
                    && next.indent <= first.indent
                {
                    break;
                }
                if self.lines[cursor].trim().is_empty() {
                    if cursor + 1 < end
                        && list_marker(self.lines[cursor + 1], self.options)
                            .is_some_and(|m| same_list(first, m))
                    {
                        loose = true;
                        cursor += 1;
                        break;
                    }
                    if cursor + 1 < end && leading_spaces(self.lines[cursor + 1]) > first.indent {
                        loose = true;
                        item.push("");
                        cursor += 1;
                        continue;
                    }
                    break;
                }
                let indent = leading_spaces(self.lines[cursor]);
                if indent <= first.indent
                    && lazy_continuation_starts_block(self.lines[cursor], self.options)
                {
                    break;
                }
                let strip = (first.indent + first.marker_width).min(indent);
                item.push(self.lines[cursor].get(strip..).unwrap_or_default());
                cursor += 1;
            }
            items.push(item);
        }
        let mut parsed = Vec::with_capacity(items.len());
        for item in items {
            parsed.push(self.parse_owned_lines(&item, depth + 1, !loose)?);
        }
        let block = if first.ordered {
            Block::OrderedList(
                ListAttributes {
                    start: first.start,
                    style: first.style,
                    delimiter: first.delimiter,
                },
                parsed,
            )
        } else {
            Block::BulletList(parsed)
        };
        Ok((block, cursor))
    }

    fn parse_pipe_table_start(
        &self,
        cursor: usize,
        end: usize,
    ) -> Option<(Vec<String>, Vec<ColumnSpec>)> {
        if !self.options.extension_enabled("pipe_tables") || cursor + 1 >= end {
            return None;
        }
        let header = table_cells(self.lines[cursor])?;
        let separators = table_cells(self.lines[cursor + 1])?;
        if header.len() != separators.len()
            || !separators.iter().all(|cell| is_table_separator(cell))
        {
            return None;
        }
        let columns = separators
            .iter()
            .map(|cell| {
                let trimmed = cell.trim();
                let left = trimmed.starts_with(':');
                let right = trimmed.ends_with(':');
                ColumnSpec {
                    alignment: match (left, right) {
                        (true, true) => Alignment::Center,
                        (true, false) => Alignment::Left,
                        (false, true) => Alignment::Right,
                        (false, false) => Alignment::Default,
                    },
                    width: None,
                }
            })
            .collect();
        Some((header, columns))
    }

    fn parse_multiline_table(&self, start: usize, end: usize) -> Option<(Table, usize)> {
        let MultilineTableBounds {
            separator,
            bottom,
            columns: bounds,
        } = multiline_table_bounds(&self.lines, start, end)?;
        let header_lines = &self.lines[start + 1..separator];
        let header = multiline_row(header_lines, &bounds);
        let mut body_rows = Vec::new();
        let mut row_lines = Vec::new();
        for line in &self.lines[separator + 1..bottom] {
            if line.trim().is_empty() {
                if !row_lines.is_empty() {
                    body_rows.push(multiline_row(&row_lines, &bounds));
                    row_lines.clear();
                }
            } else {
                row_lines.push(*line);
            }
        }
        if !row_lines.is_empty() {
            body_rows.push(multiline_row(&row_lines, &bounds));
        }
        let alignments =
            simple_table_alignments(header_lines.first().copied().unwrap_or_default(), &bounds);
        let columns = bounds
            .iter()
            .zip(alignments)
            .map(|((start, end), alignment)| ColumnSpec {
                alignment,
                width: Some((end - start + 1) as f64 / self.options.columns.max(1) as f64),
            })
            .collect();
        let mut next = bottom + 1;
        let mut caption = Caption {
            short: None,
            long: Vec::new(),
        };
        let mut attr = Attr::empty();
        if self.options.extension_enabled("table_captions") {
            while next < end && self.lines[next].trim().is_empty() {
                next += 1;
            }
            if next < end
                && let Some(text) = self.lines[next].trim().strip_prefix("Table:")
            {
                let (text, table_attr) = if self.options.extension_enabled("table_attributes") {
                    split_trailing_attr(text.trim())
                } else {
                    (text, Attr::empty())
                };
                attr = table_attr;
                caption.long = vec![Block::Plain(plain_inlines(text.trim()))];
                next += 1;
            }
        }
        let table = Table {
            attr,
            caption,
            columns,
            head: TableHead {
                attr: Attr::empty(),
                rows: vec![header],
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
        Some((table, next))
    }

    fn attach_table_caption(&self, table: &mut Table, blocks: &mut Vec<Block>) {
        if self.options.extension_enabled("table_captions")
            && let Some(Block::Para(inlines)) = blocks.last()
            && let Some(caption) = inlines_to_string(inlines).strip_prefix(": ")
        {
            let (caption, attr) = if self.options.extension_enabled("table_attributes") {
                split_trailing_attr(caption)
            } else {
                (caption, Attr::empty())
            };
            table.attr = attr;
            table.caption.long = vec![Block::Plain(plain_inlines(caption.trim()))];
            blocks.pop();
        }
    }

    fn attach_trailing_pipe_table_caption(
        &self,
        table: &mut Table,
        next: usize,
        end: usize,
    ) -> usize {
        if !self.options.extension_enabled("table_captions") || !table.caption.long.is_empty() {
            return next;
        }
        let mut caption_line = next;
        while caption_line < end && self.lines[caption_line].trim().is_empty() {
            caption_line += 1;
        }
        let Some(caption) = self
            .lines
            .get(caption_line)
            .and_then(|line| line.trim().strip_prefix(": "))
        else {
            return next;
        };
        let (caption, attr) = if self.options.extension_enabled("table_attributes") {
            split_trailing_attr(caption)
        } else {
            (caption, Attr::empty())
        };
        table.attr = attr;
        table.caption.long = vec![Block::Plain(plain_inlines(caption.trim()))];
        caption_line + 1
    }

    fn parse_simple_table(
        &self,
        start: usize,
        end: usize,
    ) -> Result<(Table, usize), MarkdownError> {
        let bounds = simple_table_columns(self.lines[start + 1]).ok_or_else(|| MarkdownError {
            line: start + 2,
            message: "malformed simple table divider".into(),
        })?;
        let header_cells = split_ranges(self.lines[start], &bounds);
        let mut body_lines = Vec::new();
        let mut cursor = start + 2;
        while cursor < end && !self.lines[cursor].trim().is_empty() {
            if simple_table_columns(self.lines[cursor]).is_some() {
                cursor += 1;
                break;
            }
            body_lines.push(self.lines[cursor]);
            cursor += 1;
        }
        let body_rows = body_lines
            .iter()
            .map(|line| grid_row(split_ranges(line, &bounds)))
            .collect();
        let columns = simple_table_alignments(self.lines[start], &bounds)
            .into_iter()
            .map(|alignment| ColumnSpec {
                alignment,
                width: None,
            })
            .collect();
        let table = Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: Vec::new(),
            },
            columns,
            head: TableHead {
                attr: Attr::empty(),
                rows: vec![grid_row(header_cells)],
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
        Ok((table, cursor))
    }

    fn parse_grid_table(&self, start: usize, end: usize) -> Result<(Table, usize), MarkdownError> {
        let boundaries = grid_separator(self.lines[start]).ok_or_else(|| MarkdownError {
            line: start + 1,
            message: "malformed grid table boundary".into(),
        })?;
        let mut cursor = start + 1;
        let mut header_rows = Vec::new();
        let mut body_rows = Vec::new();
        let mut current_cells: Vec<Vec<String>> = vec![Vec::new(); boundaries.len() - 1];
        let mut in_header = true;
        while cursor < end {
            if let Some(next_boundaries) = grid_separator(self.lines[cursor]) {
                if next_boundaries != boundaries {
                    break;
                }
                let row_text = current_cells
                    .iter()
                    .map(|lines| lines.join(" "))
                    .collect::<Vec<_>>();
                if row_text.iter().any(|text| !text.trim().is_empty()) {
                    let row = grid_row(row_text);
                    if in_header {
                        header_rows.push(row);
                    } else {
                        body_rows.push(row);
                    }
                }
                if self.lines[cursor].contains('=') {
                    in_header = false;
                }
                current_cells = vec![Vec::new(); boundaries.len() - 1];
                cursor += 1;
                if cursor < end && !self.lines[cursor].starts_with('|') {
                    break;
                }
                continue;
            }
            let line = self.lines[cursor];
            if !line.trim_start().starts_with('|') {
                break;
            }
            for (index, pair) in boundaries.windows(2).enumerate() {
                current_cells[index].push(
                    line.get(pair[0] + 1..pair[1])
                        .unwrap_or_default()
                        .trim()
                        .to_owned(),
                );
            }
            cursor += 1;
        }
        let head_rows = if in_header {
            body_rows.splice(0..0, header_rows);
            Vec::new()
        } else {
            header_rows
        };
        let head = TableHead {
            attr: Attr::empty(),
            rows: head_rows,
        };
        let table = Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: Vec::new(),
            },
            columns: boundaries
                .windows(2)
                .map(|pair| ColumnSpec {
                    alignment: Alignment::Default,
                    width: Some((pair[1] - pair[0]) as f64 / self.options.columns.max(1) as f64),
                })
                .collect(),
            head,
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
        Ok((table, cursor))
    }

    fn pipe_table_start(
        &self,
        cursor: usize,
        end: usize,
    ) -> Option<(Vec<String>, Vec<ColumnSpec>)> {
        self.parse_pipe_table_start(cursor, end)
    }

    fn parse_pipe_table(
        &self,
        header: Vec<String>,
        columns: Vec<ColumnSpec>,
        cursor: usize,
        end: usize,
    ) -> Result<(Table, usize), MarkdownError> {
        let cell = |text: &str| Cell {
            attr: Attr::empty(),
            alignment: Alignment::Default,
            row_span: 1,
            column_span: 1,
            blocks: vec![Block::Plain(plain_inlines(text.trim()))],
        };
        let row = |cells: Vec<String>| Row {
            attr: Attr::empty(),
            cells: cells.iter().map(|text| cell(text)).collect(),
        };
        let head = TableHead {
            attr: Attr::empty(),
            rows: vec![row(header)],
        };
        let mut body_rows = Vec::new();
        let mut next = cursor + 2;
        while next < end {
            let Some(cells) = table_cells(self.lines[next]) else {
                break;
            };
            if cells.len() != columns.len() {
                break;
            }
            body_rows.push(row(cells));
            next += 1;
        }
        let table = Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: Vec::new(),
            },
            columns,
            head,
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
        Ok((table, next))
    }

    fn parse_paragraph(
        &self,
        start: usize,
        end: usize,
        depth: usize,
    ) -> Result<(String, usize), MarkdownError> {
        let mut lines = vec![self.lines[start].trim()];
        let mut cursor = start + 1;
        while cursor < end && !self.lines[cursor].trim().is_empty() {
            if is_block_start(&self.lines, cursor, end, self.options, depth) {
                break;
            }
            lines.push(self.lines[cursor].trim());
            cursor += 1;
        }
        Ok((lines.join("\n"), cursor))
    }

    fn parse_owned_lines(
        &mut self,
        lines: &[&str],
        depth: usize,
        tight: bool,
    ) -> Result<Vec<Block>, MarkdownError> {
        let mut child = Parser {
            lines: lines.to_vec(),
            options: self.options,
            deferred: DeferredDefinitions::default(),
            metadata: BTreeMap::new(),
            warnings: Vec::new(),
        };
        let blocks = child.parse_blocks(0, child.lines.len(), depth, tight)?;
        self.deferred.links.extend(child.deferred.links);
        self.deferred.footnotes.extend(child.deferred.footnotes);
        self.warnings.extend(child.warnings);
        Ok(blocks)
    }
}

fn unterminated_yaml_flow_collection(value: &str) -> Option<&'static str> {
    let mut stack = Vec::new();
    let mut quote = None;
    let mut escaped = false;
    for ch in value.chars() {
        if let Some(active_quote) = quote {
            if active_quote == '"' && ch == '\\' && !escaped {
                escaped = true;
                continue;
            }
            if ch == active_quote && !escaped {
                quote = None;
            }
            escaped = false;
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '[' | '{' => stack.push(ch),
            ']' if stack.last() == Some(&'[') => {
                stack.pop();
            }
            '}' if stack.last() == Some(&'{') => {
                stack.pop();
            }
            _ => {}
        }
    }
    match stack.first() {
        Some('[') => Some("sequence"),
        Some('{') => Some("mapping"),
        _ => None,
    }
}

fn yaml_scalar(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        value[1..value.len() - 1].to_owned()
    } else {
        value.trim_end_matches(" #").to_owned()
    }
}

fn inlines_to_string(inlines: &[Inline]) -> String {
    inlines
        .iter()
        .map(|inline| match inline {
            Inline::Str(text) => text.as_str(),
            Inline::Space => " ",
            Inline::SoftBreak | Inline::LineBreak => "\n",
            _ => "",
        })
        .collect()
}

fn plain_inlines(text: &str) -> Vec<Inline> {
    if text.is_empty() {
        Vec::new()
    } else {
        vec![Inline::Str(text.to_owned())]
    }
}

fn atx_heading(line: &str, require_space: bool) -> Option<(i64, &str)> {
    if leading_spaces(line) > 3 {
        return None;
    }
    let trimmed = line.trim_start();
    let count = trimmed.bytes().take_while(|byte| *byte == b'#').count();
    if !(1..=6).contains(&count)
        || (require_space
            && !trimmed
                .as_bytes()
                .get(count)
                .is_some_and(u8::is_ascii_whitespace))
    {
        return None;
    }
    let body = trimmed[count..].trim();
    let body = body.trim_end_matches('#').trim_end();
    Some((count as i64, body))
}

fn code_fence_enabled(options: &MarkdownOptions, marker: char) -> bool {
    match marker {
        '`' => options.extension_enabled("backtick_code_blocks"),
        '~' => options.extension_enabled("fenced_code_blocks"),
        _ => false,
    }
}

fn fence_open(line: &str) -> Option<(char, usize, &str)> {
    if leading_spaces(line) > 3 {
        return None;
    }
    let trimmed = line.trim_start();
    let first = trimmed.chars().next()?;
    if !matches!(first, '`' | '~') {
        return None;
    }
    let length = trimmed
        .chars()
        .take_while(|character| *character == first)
        .count();
    if length < 3 {
        return None;
    }
    let info = trimmed[length..].trim();
    if first == '`' && info.contains('`') {
        return None;
    }
    Some((first, length, info))
}
fn fence_close(line: &str, marker: char, min_length: usize) -> bool {
    let trimmed = line.trim();
    let count = trimmed
        .chars()
        .take_while(|character| *character == marker)
        .count();
    count >= min_length && trimmed[count..].trim().is_empty()
}

fn fence_attributes(info: &str) -> (Attr, String) {
    let (before, attr) = if let Some(start) = info.find('{') {
        let end = info[start..].find('}').map(|offset| start + offset);
        if let Some(end) = end {
            (
                info[..start].trim(),
                parse_attributes(&info[start + 1..end]),
            )
        } else {
            (info, Attr::empty())
        }
    } else {
        (info, Attr::empty())
    };
    let language = before
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_start_matches('.')
        .to_owned();
    (attr, language)
}

fn split_trailing_attr(text: &str) -> (&str, Attr) {
    let text = text.trim_end();
    if !text.ends_with('}') {
        return (text, Attr::empty());
    }
    let Some(start) = text.rfind('{') else {
        return (text, Attr::empty());
    };
    (
        text[..start].trim_end(),
        parse_attributes(&text[start + 1..text.len() - 1]),
    )
}

pub(super) fn parse_attributes(text: &str) -> Attr {
    let mut attr = Attr::empty();
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut quote = None;
    for ch in text.chars() {
        if let Some(delimiter) = quote {
            if ch == delimiter {
                quote = None;
            } else {
                token.push(ch);
            }
        } else if matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !token.is_empty() {
                tokens.push(std::mem::take(&mut token));
            }
        } else {
            token.push(ch);
        }
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    for token in tokens {
        if let Some(id) = token.strip_prefix('#') {
            attr.identifier = id.to_owned();
        } else if let Some(class) = token.strip_prefix('.') {
            attr.classes.push(class.to_owned());
        } else if let Some((key, value)) = token.split_once('=') {
            attr.key_values.push((key.to_owned(), value.to_owned()));
        }
    }
    attr
}

fn div_open(line: &str) -> Option<(usize, Attr)> {
    if leading_spaces(line) > 3 {
        return None;
    }
    let trimmed = line.trim_start();
    let count = trimmed.chars().take_while(|ch| *ch == ':').count();
    if count < 3 {
        return None;
    }
    let rest = trimmed[count..].trim();
    if !rest.starts_with('{') || !rest.ends_with('}') {
        return None;
    }
    Some((count, parse_attributes(&rest[1..rest.len() - 1])))
}
fn div_close(line: &str, min_length: usize) -> bool {
    let trimmed = line.trim();
    let count = trimmed.chars().take_while(|ch| *ch == ':').count();
    count >= min_length && trimmed[count..].trim().is_empty()
}

fn list_marker(line: &str, options: &MarkdownOptions) -> Option<ListMarker> {
    let indent = leading_spaces(line);
    let rest = line.get(indent..)?;
    let bytes = rest.as_bytes();
    if bytes.len() == 1 && matches!(bytes[0], b'-' | b'+' | b'*') {
        return Some(ListMarker {
            indent,
            ordered: false,
            start: 1,
            style: ListNumberStyle::DefaultStyle,
            delimiter: ListNumberDelimiter::DefaultDelim,
            marker_width: 1,
        });
    }
    if bytes.len() >= 2 && matches!(bytes[0], b'-' | b'+' | b'*') && bytes[1].is_ascii_whitespace()
    {
        return Some(ListMarker {
            indent,
            ordered: false,
            start: 1,
            style: ListNumberStyle::DefaultStyle,
            delimiter: ListNumberDelimiter::DefaultDelim,
            marker_width: 2,
        });
    }
    if options.extension_enabled("example_lists")
        && rest.starts_with("(@)")
        && bytes.get(3).is_some_and(u8::is_ascii_whitespace)
    {
        return Some(ListMarker {
            indent,
            ordered: true,
            start: 1,
            style: ListNumberStyle::Example,
            delimiter: ListNumberDelimiter::TwoParens,
            marker_width: 4,
        });
    }
    let marker_end = bytes
        .iter()
        .position(u8::is_ascii_whitespace)
        .unwrap_or(bytes.len());
    if marker_end >= bytes.len() {
        return None;
    }
    let marker = &rest[..marker_end];
    let delimiter_byte = *marker.as_bytes().last()?;
    if !matches!(delimiter_byte, b'.' | b')') {
        return None;
    }
    let label = &marker[..marker.len() - 1];
    let (start, style) = if !label.is_empty() && label.bytes().all(|byte| byte.is_ascii_digit()) {
        (label.parse().ok()?, ListNumberStyle::Decimal)
    } else if options.extension_enabled("fancy_lists")
        && label.len() == 1
        && label.as_bytes()[0].is_ascii_lowercase()
        && !matches!(
            label.as_bytes()[0],
            b'i' | b'v' | b'x' | b'l' | b'c' | b'd' | b'm'
        )
    {
        (
            i64::from(label.as_bytes()[0] - b'a' + 1),
            ListNumberStyle::LowerAlpha,
        )
    } else if options.extension_enabled("fancy_lists") {
        let start = roman_value(label)?;
        (
            start,
            if label.bytes().all(|byte| byte.is_ascii_lowercase()) {
                ListNumberStyle::LowerRoman
            } else {
                ListNumberStyle::UpperRoman
            },
        )
    } else {
        return None;
    };
    Some(ListMarker {
        indent,
        ordered: true,
        start: if options.extension_enabled("startnum") {
            start
        } else {
            1
        },
        style,
        delimiter: if delimiter_byte == b'.' {
            ListNumberDelimiter::Period
        } else {
            ListNumberDelimiter::OneParen
        },
        marker_width: marker_end + 1,
    })
}
fn roman_value(text: &str) -> Option<i64> {
    if text.is_empty() {
        return None;
    }
    let value = |byte: u8| match byte.to_ascii_lowercase() {
        b'i' => Some(1),
        b'v' => Some(5),
        b'x' => Some(10),
        b'l' => Some(50),
        b'c' => Some(100),
        b'd' => Some(500),
        b'm' => Some(1000),
        _ => None,
    };
    let bytes = text.as_bytes();
    let mut total = 0;
    for (index, byte) in bytes.iter().copied().enumerate() {
        let current = value(byte)?;
        let next = bytes
            .get(index + 1)
            .and_then(|byte| value(*byte))
            .unwrap_or(0);
        total += if current < next { -current } else { current };
    }
    (total > 0).then_some(total)
}

fn same_list(left: ListMarker, right: ListMarker) -> bool {
    left.indent == right.indent
        && left.ordered == right.ordered
        && (!left.ordered || (left.style == right.style && left.delimiter == right.delimiter))
}
fn leading_spaces(line: &str) -> usize {
    line.bytes().take_while(|byte| *byte == b' ').count()
}
fn strip_indent(line: &str, tab_stop: usize) -> &str {
    line.strip_prefix('\t')
        .or_else(|| line.get(tab_stop..))
        .unwrap_or_default()
}
fn indented_code(line: &str, tab_stop: usize) -> bool {
    leading_spaces(line) >= tab_stop || line.starts_with('\t')
}

fn is_setext(line: &str) -> bool {
    if leading_spaces(line) > 3 {
        return false;
    }
    let trimmed = line.trim();
    !trimmed.is_empty() && trimmed.chars().all(|ch| ch == '=' || ch == '-')
}
fn is_thematic_break(line: &str) -> bool {
    if leading_spaces(line) > 3 {
        return false;
    }
    let compact: String = line.chars().filter(|ch| !ch.is_whitespace()).collect();
    compact.len() >= 3
        && ["*", "-", "_"].iter().any(|marker| {
            compact
                .chars()
                .all(|ch| ch == marker.chars().next().unwrap())
        })
}

fn dash_rule(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.len() >= 3 && trimmed.bytes().all(|byte| byte == b'-')
}

fn multiline_table_bounds(
    lines: &[&str],
    start: usize,
    end: usize,
) -> Option<MultilineTableBounds> {
    if !dash_rule(lines.get(start)?) {
        return None;
    }
    let separator = (start + 1..end).find(|index| simple_table_columns(lines[*index]).is_some())?;
    let bottom = (separator + 1..end).find(|index| dash_rule(lines[*index]))?;
    let bounds = simple_table_columns(lines[separator])?;
    Some(MultilineTableBounds {
        separator,
        bottom,
        columns: bounds,
    })
}

fn multiline_row(lines: &[&str], bounds: &[(usize, usize)]) -> Row {
    let mut cells = Vec::with_capacity(bounds.len());
    for index in 0..bounds.len() {
        let mut inlines = Vec::new();
        for line in lines {
            let text = split_ranges(line, bounds)
                .get(index)
                .cloned()
                .unwrap_or_default();
            if text.is_empty() {
                continue;
            }
            if !inlines.is_empty() {
                inlines.push(Inline::SoftBreak);
            }
            inlines.extend(plain_inlines(&text));
        }
        cells.push(Cell {
            attr: Attr::empty(),
            alignment: Alignment::Default,
            row_span: 1,
            column_span: 1,
            blocks: vec![Block::Plain(inlines)],
        });
    }
    Row {
        attr: Attr::empty(),
        cells,
    }
}

fn simple_table_columns(line: &str) -> Option<Vec<(usize, usize)>> {
    let bytes = line.as_bytes();
    let mut columns = Vec::new();
    let mut cursor = 0;
    while cursor < bytes.len() {
        if bytes[cursor] == b'-' {
            let start = cursor;
            while cursor < bytes.len() && bytes[cursor] == b'-' {
                cursor += 1;
            }
            if cursor - start < 2 {
                return None;
            }
            columns.push((start, cursor));
        } else if bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        } else {
            return None;
        }
    }
    (columns.len() >= 2).then_some(columns)
}

fn split_ranges(line: &str, ranges: &[(usize, usize)]) -> Vec<String> {
    ranges
        .iter()
        .enumerate()
        .map(|(index, (start, _end))| {
            let right = ranges.get(index + 1).map_or(line.len(), |next| next.0);
            line.get(*start..right)
                .unwrap_or_default()
                .trim()
                .to_owned()
        })
        .collect()
}

fn simple_table_alignments(header: &str, ranges: &[(usize, usize)]) -> Vec<Alignment> {
    let padded_length = ranges.last().map_or(header.len(), |(_, end)| *end);
    let mut padded_header = header.to_owned();
    if padded_header.len() < padded_length {
        padded_header.push_str(&" ".repeat(padded_length - padded_header.len()));
    }
    ranges
        .iter()
        .map(|(start, end)| {
            let cell = padded_header.get(*start..*end).unwrap_or_default();
            if cell.trim().is_empty() {
                return Alignment::Default;
            }
            let leading = cell.len() - cell.trim_start().len();
            let trailing = cell.len() - cell.trim_end().len();
            if leading == 0 && trailing == 0 {
                Alignment::Default
            } else if leading > 0 && trailing == 0 {
                Alignment::Right
            } else if leading == 0 && trailing > 0 {
                Alignment::Left
            } else {
                Alignment::Center
            }
        })
        .collect()
}

fn grid_separator(line: &str) -> Option<Vec<usize>> {
    let trimmed = line.trim_end();
    if !trimmed.starts_with('+') || !trimmed.ends_with('+') {
        return None;
    }
    let positions = trimmed
        .match_indices('+')
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    if positions.len() < 2 {
        return None;
    }
    let mut previous = 0;
    for &position in positions.iter().skip(1) {
        let part = trimmed.get(previous + 1..position)?;
        if part.is_empty() || !part.chars().all(|ch| ch == '-' || ch == '=') {
            return None;
        }
        previous = position;
    }
    Some(positions)
}

fn grid_row(cells: Vec<String>) -> Row {
    Row {
        attr: Attr::empty(),
        cells: cells
            .into_iter()
            .map(|text| Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: vec![Block::Plain(plain_inlines(text.trim()))],
            })
            .collect(),
    }
}

fn single_column_fallback_table(lines: &[&str], alignment: Alignment) -> Table {
    let body_rows = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| Row {
            attr: Attr::empty(),
            cells: vec![Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: vec![Block::Plain(plain_inlines(line.trim()))],
            }],
        })
        .collect();
    Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: vec![ColumnSpec {
            alignment,
            width: None,
        }],
        head: TableHead {
            attr: Attr::empty(),
            rows: Vec::new(),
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
    }
}

fn table_cells(line: &str) -> Option<Vec<String>> {
    let trimmed = line.trim();
    if !trimmed.contains('|') {
        return None;
    }

    let trimmed = trimmed
        .strip_prefix('|')
        .unwrap_or(trimmed)
        .strip_suffix('|')
        .unwrap_or_else(|| trimmed.strip_prefix('|').unwrap_or(trimmed));
    let mut cells = vec![String::new()];
    let mut chars = trimmed.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                cells.last_mut().expect("at least one cell").push('|');
            }
            '|' => cells.push(String::new()),
            _ => cells.last_mut().expect("at least one cell").push(ch),
        }
    }
    Some(
        cells
            .into_iter()
            .map(|cell| cell.trim().to_owned())
            .collect(),
    )
}
fn is_table_separator(cell: &str) -> bool {
    let trimmed = cell.trim();
    let core = trimmed.trim_matches(':');
    !core.is_empty() && core.chars().all(|ch| ch == '-')
}

fn html_div_open(line: &str) -> Option<Attr> {
    let trimmed = line.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("<div") || !lower.ends_with('>') || lower.starts_with("</div") {
        return None;
    }
    let rest = trimmed.get(4..trimmed.len() - 1)?;
    if rest.contains('<') {
        return None;
    }
    Some(parse_html_attributes(rest))
}
fn html_div_close(line: &str) -> bool {
    let lower = line.trim().to_ascii_lowercase();
    lower == "</div>"
}
fn parse_html_attributes(text: &str) -> Attr {
    let mut attr = Attr::empty();
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut quote = None;
    for ch in text.chars() {
        if let Some(delimiter) = quote {
            if ch == delimiter {
                quote = None;
            } else {
                token.push(ch);
            }
        } else if matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !token.is_empty() {
                tokens.push(std::mem::take(&mut token));
            }
        } else {
            token.push(ch);
        }
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    for token in tokens {
        let Some((key, value)) = token.split_once('=') else {
            continue;
        };
        match key.to_ascii_lowercase().as_str() {
            "id" => attr.identifier = value.to_owned(),
            "class" => attr
                .classes
                .extend(value.split_whitespace().map(str::to_owned)),
            _ => attr.key_values.push((key.to_owned(), value.to_owned())),
        }
    }
    attr
}

fn raw_tex_block_start(line: &str) -> bool {
    if leading_spaces(line) > 3 {
        return false;
    }
    let Some(environment) = line
        .trim_start()
        .strip_prefix("\\begin{")
        .and_then(|value| value.split_once('}').map(|(environment, _)| environment))
    else {
        return false;
    };
    !matches!(
        environment,
        "math"
            | "displaymath"
            | "equation"
            | "equation*"
            | "align"
            | "align*"
            | "gather"
            | "gather*"
            | "multline"
            | "multline*"
            | "flalign"
            | "flalign*"
            | "eqnarray"
            | "eqnarray*"
    )
}

fn html_inline_container(line: &str) -> Option<(String, String, String)> {
    let trimmed = line.trim();
    let opening_end = trimmed.find('>')?;
    let opening = &trimmed[..=opening_end];
    let tag = opening
        .strip_prefix('<')?
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .next()?;
    let normalized_tag = tag.to_ascii_lowercase();
    if !matches!(
        normalized_tag.as_str(),
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "div"
            | "dl"
            | "fieldset"
            | "figure"
            | "footer"
            | "form"
            | "header"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "section"
            | "table"
            | "ul"
    ) || opening.ends_with("/>")
        || opening.starts_with("<!--")
    {
        return None;
    }
    let closing = format!("</{normalized_tag}>");
    let content = &trimmed[opening_end + 1..];
    let closing_start = content.to_ascii_lowercase().rfind(&closing)?;
    if !content[closing_start + closing.len()..].trim().is_empty() {
        return None;
    }
    Some((
        opening.to_owned(),
        content[..closing_start].trim().to_owned(),
        content[closing_start..closing_start + closing.len()].to_owned(),
    ))
}

fn html_block_start(line: &str) -> bool {
    if leading_spaces(line) > 3 {
        return false;
    }
    let trimmed = line.trim_start().to_ascii_lowercase();
    [
        "<address",
        "<article",
        "<aside",
        "<blockquote",
        "<div",
        "<dl",
        "<fieldset",
        "<figure",
        "<footer",
        "<form",
        "<h1",
        "<h2",
        "<h3",
        "<h4",
        "<h5",
        "<h6",
        "<header",
        "<hr",
        "<iframe",
        "<main",
        "<nav",
        "<ol",
        "<p",
        "<pre",
        "<script",
        "<section",
        "<style",
        "<table",
        "<ul",
        "<!--",
        "<!doctype",
    ]
    .iter()
    .any(|prefix| trimmed.starts_with(prefix))
}

fn parse_link_definition(
    line: &str,
    allow_footnote_label: bool,
) -> Option<(String, folio_core::model::Target)> {
    let rest = line.trim_start().strip_prefix('[')?;
    let close = rest.find("]:")?;
    let label = rest[..close].trim().to_owned();
    let target = rest[close + 2..].trim();
    if label.is_empty() || (label.starts_with('^') && !allow_footnote_label) || target.is_empty() {
        return None;
    }
    if label.starts_with('^') && allow_footnote_label {
        return Some((
            label,
            folio_core::model::Target {
                url: target.split_whitespace().collect::<Vec<_>>().join("%20"),
                title: String::new(),
            },
        ));
    }
    let (url, title) = if let Some(bracketed) = target.strip_prefix('<') {
        let (url, trailing) = bracketed.split_once('>')?;
        (url.to_owned(), parse_reference_title(trailing.trim()))
    } else {
        let mut parts = target.splitn(2, char::is_whitespace);
        let url = parts.next()?.to_owned();
        (
            url,
            parse_reference_title(parts.next().unwrap_or_default().trim()),
        )
    };
    Some((label, folio_core::model::Target { url, title }))
}

fn parse_reference_title(title: &str) -> String {
    let title = title.trim();
    if title.len() >= 2
        && matches!(title.as_bytes()[0], b'\'' | b'"' | b'(')
        && matches!(title.as_bytes()[title.len() - 1], b'\'' | b'"' | b')')
    {
        title[1..title.len() - 1].to_owned()
    } else {
        String::new()
    }
}
fn parse_footnote_definition(line: &str) -> Option<(String, &str)> {
    let rest = line
        .trim_start()
        .strip_prefix("[^ ")
        .or_else(|| line.trim_start().strip_prefix("[^"))?;
    let close = rest
        .find("]: ")
        .or_else(|| rest.find("]:"))
        .unwrap_or(rest.len());
    if close == rest.len() {
        return None;
    }
    let label = rest[..close].trim().to_owned();
    let after = rest[close + 2..].trim_start();
    Some((label, after))
}
fn normalize_label(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn is_definition(line: &str) -> bool {
    let trimmed = line.trim_start();
    matches!(trimmed.as_bytes().first(), Some(b':' | b'~'))
        && trimmed
            .as_bytes()
            .get(1)
            .is_none_or(u8::is_ascii_whitespace)
}
fn definition_content(line: &str) -> &str {
    line.trim_start().get(1..).unwrap_or_default().trim_start()
}

fn line_block_start(lines: &[&str], cursor: usize, _end: usize, options: &MarkdownOptions) -> bool {
    let line = lines[cursor];
    if !options.extension_enabled("line_blocks")
        || leading_spaces(line) > 3
        || !line.trim_start().starts_with('|')
    {
        return false;
    }
    if !options.extension_enabled("pipe_tables")
        && (is_pipe_table_separator(line)
            || (cursor > 0 && is_pipe_table_separator(lines[cursor - 1])))
    {
        return false;
    }
    true
}

fn is_pipe_table_separator(line: &str) -> bool {
    table_cells(line)
        .is_some_and(|cells| !cells.is_empty() && cells.iter().all(|cell| is_table_separator(cell)))
}

fn lazy_continuation_starts_block(line: &str, options: &MarkdownOptions) -> bool {
    fence_open(line).is_some_and(|(marker, _, _)| code_fence_enabled(options, marker))
        || (options.extension_enabled("fenced_divs") && div_open(line).is_some())
        || (leading_spaces(line) <= 3
            && line.trim_start().starts_with('>')
            && !options.extension_enabled("blank_before_blockquote"))
}

fn is_block_start(
    lines: &[&str],
    cursor: usize,
    end: usize,
    options: &MarkdownOptions,
    depth: usize,
) -> bool {
    let line = lines[cursor];
    (atx_heading(line, options.extension_enabled("space_in_atx_header")).is_some()
        && (!options.extension_enabled("blank_before_header")
            || cursor == 0
            || lines[cursor - 1].trim().is_empty()))
        || fence_open(line).is_some_and(|(marker, _, _)| code_fence_enabled(options, marker))
        || (options.extension_enabled("fenced_divs") && div_open(line).is_some())
        || (leading_spaces(line) <= 3
            && line.trim_start().starts_with('>')
            && (!options.extension_enabled("blank_before_blockquote")
                || cursor == 0
                || lines[cursor - 1].trim().is_empty()))
        || (list_marker(line, options).is_some_and(|marker| depth > 0 || marker.indent <= 3)
            && (depth > 0
                || options.extension_enabled("lists_without_preceding_blankline")
                || cursor == 0
                || lines[cursor - 1].trim().is_empty()))
        || is_thematic_break(line)
        || (options.extension_enabled("raw_html") && html_block_start(line))
        || (options.extension_enabled("raw_tex") && raw_tex_block_start(line))
        || line_block_start(lines, cursor, end, options)
        || (options.extension_enabled("grid_tables") && grid_separator(line).is_some())
        || (options.extension_enabled("multiline_tables")
            && multiline_table_bounds(lines, cursor, end).is_some())
        || (options.extension_enabled("simple_tables")
            && cursor + 1 < end
            && simple_table_columns(lines[cursor + 1]).is_some())
        || (options.extension_enabled("definition_lists")
            && cursor + 1 < end
            && is_definition(lines[cursor + 1]))
        || (cursor + 1 < end && is_setext(lines[cursor + 1]))
        || (options.extension_enabled("pipe_tables")
            && cursor + 1 < end
            && table_cells(line).is_some()
            && table_cells(lines[cursor + 1])
                .is_some_and(|cells| cells.iter().all(|cell| is_table_separator(cell))))
}

#[cfg(test)]
mod tests {
    use super::{MarkdownError, MarkdownOptions, parse, table_cells};
    use folio_core::model::{
        Alignment, Block, Inline, ListNumberDelimiter, ListNumberStyle, MetaValue,
    };

    fn blocks(input: &str) -> Vec<Block> {
        parse(input, &MarkdownOptions::default())
            .unwrap()
            .document
            .blocks
    }

    #[test]
    fn parses_headings_paragraphs_and_yaml_metadata() {
        let parsed = parse(
            "---\ntitle: Example\n---\n# Hello {#intro .lead}\n\nText here\n",
            &MarkdownOptions::default(),
        )
        .unwrap();
        assert_eq!(
            parsed.document.metadata["title"],
            MetaValue::Inlines(vec![Inline::Str("Example".into())])
        );
        assert!(
            matches!(&parsed.document.blocks[0], Block::Header(1, attr, _) if attr.identifier == "intro" && attr.classes == ["lead"])
        );
        assert!(matches!(&parsed.document.blocks[1], Block::Para(_)));
    }

    #[test]
    fn adjacent_atx_headings_each_start_a_new_heading() {
        // `blank_before_header` only suppresses a heading that would interrupt an
        // *open paragraph*; a `#` line that follows another heading, fence, list,
        // blockquote, or rule is a normal block and must parse as a heading.
        let parsed = blocks("# One\n# Two\n### Three\n");
        assert_eq!(parsed.len(), 3);
        assert!(matches!(parsed[0], Block::Header(1, _, _)));
        assert!(matches!(parsed[1], Block::Header(1, _, _)));
        assert!(matches!(parsed[2], Block::Header(3, _, _)));

        // A heading immediately after a fenced code block is still a heading.
        let parsed = blocks("```\ncode\n```\n# After fence\n");
        assert!(matches!(parsed[0], Block::CodeBlock(_, _)));
        assert!(matches!(parsed[1], Block::Header(1, _, _)));
    }

    #[test]
    fn bare_bullet_continuations_are_markdown_specific() {
        for format in [
            "markdown",
            "markdown_github",
            "markdown_mmd",
            "markdown_phpextra",
            "markdown_strict",
        ] {
            let parsed = parse(
                "-\noutside\n",
                &MarkdownOptions::for_format(format).unwrap(),
            )
            .unwrap();
            assert!(
                matches!(parsed.document.blocks.as_slice(), [Block::BulletList(items)]
                if matches!(items[0].as_slice(), [Block::Plain(inlines)] if inlines == &[Inline::Str("outside".into())])),
                "bare bullet should continue in {format}"
            );
        }

        for format in ["commonmark", "commonmark_x", "gfm"] {
            let parsed = parse(
                "-\noutside\n",
                &MarkdownOptions::for_format(format).unwrap(),
            )
            .unwrap();
            assert!(
                matches!(parsed.document.blocks.as_slice(), [Block::BulletList(items), Block::Para(_)]
                if items[0].is_empty()),
                "bare bullet should not continue in {format}"
            );
        }
    }

    #[test]
    fn list_and_quote_start_a_new_block_after_a_heading() {
        // A `- ` item or `> ` quote on the line after a heading is a fresh block,
        // not a continuation of the heading text. The reference parser produces a
        // heading followed by a list/quote; the old blank-line requirement in the
        // block dispatcher collapsed both into a trailing paragraph.
        let parsed = blocks("# A\n- b\n");
        assert_eq!(parsed.len(), 2);
        assert!(matches!(parsed[0], Block::Header(1, _, _)));
        assert!(matches!(parsed[1], Block::BulletList(_)));

        let parsed = blocks("# A\n> b\n");
        assert_eq!(parsed.len(), 2);
        assert!(matches!(parsed[0], Block::Header(1, _, _)));
        assert!(matches!(parsed[1], Block::BlockQuote(_)));

        // The same holds after a fenced code block and a thematic break.
        let parsed = blocks("```\ncode\n```\n- b\n");
        assert!(matches!(parsed[0], Block::CodeBlock(_, _)));
        assert!(matches!(parsed[1], Block::BulletList(_)));

        let parsed = blocks("---\n- b\n");
        assert!(matches!(parsed[0], Block::HorizontalRule));
        assert!(matches!(parsed[1], Block::BulletList(_)));
    }

    #[test]
    fn unterminated_yaml_fence_is_a_thematic_break() {
        // A leading `---` with no closing fence is not metadata; it is a thematic
        // break and the rest of the document parses normally (matching the
        // reference). A closed fence still parses as metadata.
        let parsed = blocks("---\n# B\n");
        assert!(matches!(parsed[0], Block::HorizontalRule));
        assert!(matches!(parsed[1], Block::Header(1, _, _)));

        let parsed = blocks("---\ntitle: x\n");
        assert!(matches!(parsed[0], Block::HorizontalRule));
        assert!(matches!(parsed[1], Block::Para(_)));

        // A closed fence still parses as metadata.
        let parsed = parse("---\ntitle: x\n---\n# B\n", &MarkdownOptions::default()).unwrap();
        assert_eq!(
            parsed.document.metadata["title"],
            MetaValue::Inlines(vec![Inline::Str("x".into())])
        );
        assert!(matches!(parsed.document.blocks[0], Block::Header(1, _, _)));
    }

    #[test]
    fn space_in_atx_header_extension_requires_space() {
        let parsed = parse("#No space\n", &MarkdownOptions::default()).unwrap();
        assert!(matches!(
            parsed.document.blocks.as_slice(),
            [Block::Para(_)]
        ));
        let options = MarkdownOptions::default()
            .apply_overrides(&[crate::registry::ExtensionOverride {
                name: "space_in_atx_header".into(),
                enabled: false,
            }])
            .unwrap();
        let parsed = parse("#No space\n", &options).unwrap();
        assert!(matches!(
            parsed.document.blocks.as_slice(),
            [Block::Header(1, _, _)]
        ));
    }

    #[test]
    fn definition_lists_use_plain_tight_definition_blocks() {
        let parsed = blocks("Term\n: definition\n");
        assert_eq!(
            parsed,
            [Block::DefinitionList(vec![(
                vec![Inline::Str("Term".into())],
                vec![vec![Block::Plain(vec![Inline::Str("definition".into())])]],
            )])]
        );
    }

    #[test]
    fn definition_list_entries_share_the_list_and_blank_lines_split_terms() {
        let parsed = blocks("First term\n: first definition\n\nSecond term\n: second definition\n");
        assert!(matches!(&parsed[0], Block::DefinitionList(entries) if entries.len() == 2));
        let parsed = blocks("Term\n: first\ncontinued\n: second\n");
        assert!(matches!(&parsed[0], Block::DefinitionList(entries)
            if entries.len() == 1 && entries[0].1.len() == 2));
    }

    #[test]
    fn heading_identifiers_are_generated_and_deduplicated_by_extension() {
        let parsed = parse(
            "# Hello, World!\n\n# Hello World\n",
            &MarkdownOptions::default(),
        )
        .unwrap();
        assert!(
            matches!(&parsed.document.blocks[0], Block::Header(1, attr, _) if attr.identifier == "hello-world")
        );
        assert!(
            matches!(&parsed.document.blocks[1], Block::Header(1, attr, _) if attr.identifier == "hello-world-1")
        );
        let options = MarkdownOptions::default()
            .apply_overrides(&[crate::registry::ExtensionOverride {
                name: "auto_identifiers".into(),
                enabled: false,
            }])
            .unwrap();
        let parsed = parse("# Plain\n", &options).unwrap();
        assert!(
            matches!(&parsed.document.blocks[0], Block::Header(1, attr, _) if attr.identifier.is_empty())
        );
    }

    #[test]
    fn pandoc_title_block_maps_title_authors_and_date() {
        let parsed = parse(
            "% My Title\n% Alice; Bob\n% 2026\n\nbody\n",
            &MarkdownOptions::default(),
        )
        .unwrap();
        assert_eq!(
            parsed.document.metadata["title"],
            MetaValue::Inlines(vec![
                Inline::Str("My".into()),
                Inline::Space,
                Inline::Str("Title".into())
            ])
        );
        assert_eq!(
            parsed.document.metadata["author"],
            MetaValue::List(vec![
                MetaValue::Inlines(vec![Inline::Str("Alice".into())]),
                MetaValue::Inlines(vec![Inline::Str("Bob".into())])
            ])
        );
        assert_eq!(
            parsed.document.metadata["date"],
            MetaValue::Inlines(vec![Inline::Str("2026".into())])
        );
        assert!(matches!(
            parsed.document.blocks.as_slice(),
            [Block::Para(_)]
        ));
    }

    #[test]
    fn yaml_metadata_scalars_and_sequences_keep_their_pandoc_types() {
        let parsed = parse(
            "---\nenabled: true\nlabels:\n  - alpha\n  - beta\n---\n",
            &MarkdownOptions::default(),
        )
        .unwrap();
        assert_eq!(parsed.document.metadata["enabled"], MetaValue::Bool(true));
        assert_eq!(
            parsed.document.metadata["labels"],
            MetaValue::List(vec![
                MetaValue::Inlines(vec![Inline::Str("alpha".into())]),
                MetaValue::Inlines(vec![Inline::Str("beta".into())]),
            ])
        );
    }

    #[test]
    fn fenced_code_and_fenced_div_preserve_attributes_and_content() {
        let parsed = parse(
            "```rust {.checked #code}\nfn main() {}\n```\n\n::: {.outer}\n## Inside\n:::\n",
            &MarkdownOptions::default(),
        )
        .unwrap();
        assert!(
            matches!(&parsed.document.blocks[0], Block::CodeBlock(attr, code) if attr.identifier == "code" && attr.classes == ["rust", "checked"] && code == "fn main() {}")
        );
        assert!(
            matches!(&parsed.document.blocks[1], Block::Div(attr, content) if attr.classes == ["outer"] && matches!(content[0], Block::Header(2, _, _)))
        );
    }

    #[test]
    fn nested_lists_and_block_quotes_retain_structure() {
        let parsed = blocks("> quote\n>\n> - outer\n>   - inner\n\n1. first\n2. second\n");
        assert!(
            matches!(&parsed[0], Block::BlockQuote(children) if matches!(&children[1], Block::BulletList(items) if matches!(&items[0][1], Block::BulletList(_))))
        );
        assert!(
            matches!(&parsed[1], Block::OrderedList(attrs, items) if attrs.start == 1 && items.len() == 2)
        );
    }

    #[test]
    fn tables_nest_inside_lists_and_block_quotes() {
        let parsed = blocks(
            "- first\n  | A | B |\n  |---|---|\n  | x | y |\n\n> | A | B |\n> |---|---|\n> | x | y |\n",
        );
        assert!(matches!(&parsed[0], Block::BulletList(items)
            if matches!(items[0].as_slice(), [Block::Plain(_), Block::Table(_)])));
        assert!(matches!(&parsed[1], Block::BlockQuote(blocks)
            if matches!(blocks.as_slice(), [Block::Table(_)])));

        let parsed = blocks(
            "- table\n\n  --------------------\n    A   B\n  --- ---\n    a   b\n  --------------------\n",
        );
        assert!(
            matches!(&parsed[0], Block::BulletList(items)
            if matches!(items[0].as_slice(), [Block::Para(_), Block::Table(_)])),
            "{parsed:#?}"
        );
    }

    #[test]
    fn lazy_list_and_blockquote_continuations_stop_at_container_boundaries() {
        let parsed = blocks(
            "- item\ncontinued\n\noutside\n\n- text\n# unprefixed heading\n\n> quote\ncontinued\n\n> fenced\n```\ncode\n```\n",
        );
        assert!(matches!(&parsed[0], Block::BulletList(items)
            if matches!(items[0].as_slice(), [Block::Plain(inlines)]
                if inlines.iter().any(|inline| inline == &Inline::SoftBreak))));
        assert!(matches!(parsed[1], Block::Para(_)));
        assert!(matches!(&parsed[2], Block::BulletList(items)
            if matches!(items[0].as_slice(), [Block::Plain(inlines)]
                if inlines.iter().any(|inline| inline == &Inline::Str("#".into())))));
        assert!(
            matches!(&parsed[3], Block::BlockQuote(inner)
            if matches!(inner.first(), Some(Block::Para(inlines))
                if inlines.iter().any(|inline| inline == &Inline::SoftBreak))),
            "{parsed:#?}"
        );
        assert!(
            parsed
                .iter()
                .any(|block| matches!(block, Block::CodeBlock(_, _)))
        );
    }

    #[test]
    fn multiline_list_items_keep_loose_paragraphs_and_nested_lists() {
        let parsed = blocks("- first\n  continuation\n\n  - nested\n- second\n");
        assert!(matches!(&parsed[0], Block::BulletList(items)
            if matches!(items[0].as_slice(), [Block::Para(_), Block::BulletList(_)])
                && matches!(items[1].as_slice(), [Block::Para(_)])));
    }

    #[test]
    fn pipe_tables_capture_alignment_and_ordered_cells() {
        let parsed = blocks("| A | B |\n|:--|--:|\n| left | right |\n");
        let Block::Table(table) = &parsed[0] else {
            panic!("expected table")
        };
        assert_eq!(
            table.columns[0].alignment,
            folio_core::model::Alignment::Left
        );
        assert_eq!(
            table.columns[1].alignment,
            folio_core::model::Alignment::Right
        );
        assert_eq!(
            table.bodies[0].body_rows[0].cells[1].blocks,
            [Block::Plain(vec![Inline::Str("right".into())])]
        );
    }

    #[test]
    fn fancy_and_example_list_extensions_select_numbering_styles() {
        let parsed = blocks("i. roman\nii. next\n\na. alpha\nb. next\n\n(@) example\n(@) again\n");
        assert!(
            matches!(&parsed[0], Block::OrderedList(attrs, items) if attrs.style == ListNumberStyle::LowerRoman && items.len() == 2)
        );
        assert!(
            matches!(&parsed[1], Block::OrderedList(attrs, items) if attrs.style == ListNumberStyle::LowerAlpha && items.len() == 2)
        );
        assert!(
            matches!(&parsed[2], Block::OrderedList(attrs, items) if attrs.style == ListNumberStyle::Example && attrs.delimiter == ListNumberDelimiter::TwoParens && items.len() == 2)
        );

        let options = MarkdownOptions::default()
            .apply_overrides(&[crate::registry::ExtensionOverride {
                name: "fancy_lists".into(),
                enabled: false,
            }])
            .unwrap();
        let parsed = parse("a. not a fancy list\n", &options).unwrap();
        assert!(matches!(
            parsed.document.blocks.as_slice(),
            [Block::Para(_)]
        ));
    }

    #[test]
    fn four_space_indentation_prevents_block_interruptors() {
        let parsed = parse(
            "    # Not a heading\n    > Not a quote\n    ---\n    ```\n    code\n    ```\n",
            &MarkdownOptions::default(),
        )
        .unwrap();
        assert!(
            matches!(&parsed.document.blocks[..], [Block::CodeBlock(attr, text)]
            if attr == &folio_core::model::Attr::empty() && text.contains("# Not a heading")
                && text.contains("> Not a quote") && text.contains("```"))
        );
    }

    #[test]
    fn tab_indented_code_removes_only_the_indent_tab() {
        assert!(matches!(blocks("\tTabbed code\n").as_slice(),
            [Block::CodeBlock(_, text)] if text == "Tabbed code"));
    }

    #[test]
    fn four_space_rule_does_not_override_indented_code_in_pandoc_3_14() {
        let parsed = blocks("    ***\n");
        assert!(matches!(parsed.as_slice(), [Block::CodeBlock(_, _)]));
        let options = MarkdownOptions::default()
            .apply_overrides(&[crate::registry::ExtensionOverride {
                name: "four_space_rule".into(),
                enabled: true,
            }])
            .unwrap();
        let parsed = parse("    ***\n", &options).unwrap();
        assert!(matches!(
            parsed.document.blocks.as_slice(),
            [Block::CodeBlock(_, _)]
        ));
    }

    #[test]
    fn setext_heading_wins_the_single_separator_ambiguity() {
        let parsed = blocks("Title\n-----\ntext\n");
        assert!(matches!(
            parsed.as_slice(),
            [Block::Header(2, _, _), Block::Para(_)]
        ));
        let parsed = blocks("Title {#title}\n-----\n");
        assert!(matches!(&parsed[0], Block::Header(2, attr, inlines)
            if attr.identifier == "title" && inlines.as_slice() == [Inline::Str("Title".into())]));
    }

    #[test]
    fn simple_tables_capture_column_cells_and_rows() {
        let parsed = blocks(
            "  Right   Left   Centered   Default\n-------  ------ ---------- -------\n    12      12         12        12\n   123     123        123       123\n",
        );
        let Block::Table(table) = &parsed[0] else {
            panic!("expected simple table")
        };
        assert_eq!(table.head.rows[0].cells.len(), 4);
        assert_eq!(
            table
                .columns
                .iter()
                .map(|column| column.alignment)
                .collect::<Vec<_>>(),
            [
                Alignment::Right,
                Alignment::Center,
                Alignment::Center,
                Alignment::Right
            ]
        );
        assert_eq!(
            table.head.rows[0].cells[0].blocks,
            [Block::Plain(vec![Inline::Str("Right".into())])]
        );
        assert_eq!(table.bodies[0].body_rows.len(), 2);
        assert_eq!(
            table.bodies[0].body_rows[1].cells[3].blocks,
            [Block::Plain(vec![Inline::Str("123".into())])]
        );
        assert!(matches!(
            blocks("A   B\n--- ---\na   b\n--- ---\n").as_slice(),
            [Block::Table(_)]
        ));
    }

    #[test]
    fn pipe_table_cells_preserve_escaped_pipes() {
        assert_eq!(
            table_cells("| left | a\\|b | c |").unwrap(),
            ["left", "a|b", "c"]
        );
        assert_eq!(
            table_cells("left | middle | right").unwrap(),
            ["left", "middle", "right"]
        );
    }

    #[test]
    fn grid_tables_capture_header_and_body_rows() {
        let parsed = blocks(
            "+---------------+-------+\n| Fruit         | Price |\n+===============+=======+\n| Apple         | 2     |\n+---------------+-------+\n",
        );
        let Block::Table(table) = &parsed[0] else {
            panic!("expected grid table")
        };
        assert_eq!(
            table.head.rows[0].cells[0].blocks,
            [Block::Plain(vec![Inline::Str("Fruit".into())])]
        );
        assert_eq!(
            table.bodies[0].body_rows[0].cells[1].blocks,
            [Block::Plain(vec![Inline::Str("2".into())])]
        );
        assert!((table.columns[0].width.unwrap() - 16.0 / 72.0).abs() < f64::EPSILON);
        assert!((table.columns[1].width.unwrap() - 8.0 / 72.0).abs() < f64::EPSILON);

        let options = MarkdownOptions::default()
            .apply_overrides(&[crate::registry::ExtensionOverride {
                name: "grid_tables".into(),
                enabled: false,
            }])
            .unwrap();
        let parsed = parse("+---+\n| x |\n+---+\n", &options).unwrap();
        assert!(
            parsed
                .document
                .blocks
                .iter()
                .all(|block| !matches!(block, Block::Table(_)))
        );
    }

    #[test]
    fn gfm_identifiers_resolve_implicit_heading_references_without_rewriting_inline_targets() {
        let options = MarkdownOptions::for_format("markdown")
            .unwrap()
            .apply_overrides(&[crate::registry::ExtensionOverride {
                name: "gfm_auto_identifiers".into(),
                enabled: true,
            }])
            .unwrap();
        let parsed = parse("# 42 Cats\n\n[42 Cats]\n\n[link](#42%20Cats)\n", &options).unwrap();
        let [
            Block::Header(_, attr, _),
            Block::Para(implicit_inlines),
            Block::Para(explicit_inlines),
        ] = parsed.document.blocks.as_slice()
        else {
            panic!(
                "unexpected GFM heading-reference document: {:?}",
                parsed.document.blocks
            );
        };
        let [Inline::Link(_, _, implicit_target)] = implicit_inlines.as_slice() else {
            panic!("implicit heading text did not resolve to one link");
        };
        let [Inline::Link(_, _, explicit_target)] = explicit_inlines.as_slice() else {
            panic!("explicit inline link changed shape");
        };
        assert_eq!(attr.identifier, "42-cats");
        assert_eq!(implicit_target.url, "#42-cats");
        assert_eq!(explicit_target.url, "#42%20Cats");
    }

    #[test]
    fn deferred_reference_definitions_are_case_folded_and_last_wins() {
        let parsed = parse(
            "[Topic]: <https://first.example> \"first title\"\n\n[topic]: https://second.example 'second title'\n\n[^note]: first\n\n[^NOTE]: second\n",
            &MarkdownOptions::default(),
        ).unwrap();
        let link = &parsed.deferred.links["topic"];
        assert_eq!(link.target.url, "https://second.example");
        assert_eq!(link.target.title, "second title");
        assert_eq!(
            parsed.deferred.footnotes["note"].blocks,
            [Block::Para(vec![Inline::Str("second".into())])]
        );
        assert_eq!(parsed.warnings.len(), 2);
        assert_eq!(
            parsed.warnings[0].message,
            "Duplicate link reference '[topic]' at line 3 column 1"
        );
    }

    #[test]
    fn table_captions_and_attributes_follow_extension_state() {
        let parsed = parse(
            ": Caption text {#table}\n\n| A |\n|---|\n| x |\n",
            &MarkdownOptions::default(),
        )
        .unwrap();
        let Block::Table(table) = &parsed.document.blocks[0] else {
            panic!("expected table")
        };
        assert_eq!(table.attr.identifier, "table");
        assert_eq!(
            table.caption.long,
            [Block::Plain(vec![
                Inline::Str("Caption".into()),
                Inline::Space,
                Inline::Str("text".into())
            ])]
        );

        let overrides = [crate::registry::ExtensionOverride {
            name: "table_captions".into(),
            enabled: false,
        }];
        let options = MarkdownOptions::default()
            .apply_overrides(&overrides)
            .unwrap();
        let parsed = parse(": Caption text\n\n| A |\n|---|\n| x |\n", &options).unwrap();
        assert!(matches!(
            parsed.document.blocks.as_slice(),
            [Block::Para(_), Block::Table(_)]
        ));

        let options = MarkdownOptions::default()
            .apply_overrides(&[crate::registry::ExtensionOverride {
                name: "table_attributes".into(),
                enabled: false,
            }])
            .unwrap();
        let parsed = parse(": Caption {#table}\n\n| A |\n|---|\n| x |\n", &options).unwrap();
        assert!(matches!(&parsed.document.blocks[0], Block::Table(table)
            if table.attr.identifier.is_empty()
                && table.caption.long == [Block::Plain(vec![Inline::Str("Caption".into()), Inline::Space, Inline::Str("{#table}".into())])]));
    }

    #[test]
    fn pipe_table_captions_after_the_table_attach_and_leave_following_blocks() {
        let source = "| Head |\n| --- |\n| cell |\n\n: Caption {#table}\n\nAfter.\n";
        let parsed = parse(source, &MarkdownOptions::default()).unwrap();
        let [Block::Table(table), Block::Para(after)] = parsed.document.blocks.as_slice() else {
            panic!("expected a captioned table followed by a paragraph")
        };
        assert_eq!(table.attr.identifier, "table");
        assert_eq!(
            table.caption.long,
            [Block::Plain(vec![Inline::Str("Caption".into())])]
        );
        assert_eq!(after, &[Inline::Str("After.".into())]);

        let immediate = parse(
            "| Head |\n| --- |\n| cell |\n: Immediate caption\n",
            &MarkdownOptions::default(),
        )
        .unwrap();
        assert!(matches!(
            immediate.document.blocks.as_slice(),
            [Block::Table(table)]
                if table.caption.long == [Block::Plain(vec![
                    Inline::Str("Immediate".into()),
                    Inline::Space,
                    Inline::Str("caption".into()),
                ])]
        ));

        let options = MarkdownOptions::default()
            .apply_overrides(&[crate::registry::ExtensionOverride {
                name: "table_captions".into(),
                enabled: false,
            }])
            .unwrap();
        let parsed = parse(source, &options).unwrap();
        assert!(matches!(
            parsed.document.blocks.as_slice(),
            [Block::Table(_), Block::Para(_), Block::Para(_)]
        ));
    }

    #[test]
    fn extension_overrides_are_ordered_and_unknown_extensions_fail() {
        let overrides = [
            crate::registry::ExtensionOverride {
                name: "fenced_code_blocks".into(),
                enabled: false,
            },
            crate::registry::ExtensionOverride {
                name: "fenced_code_blocks".into(),
                enabled: true,
            },
        ];
        let options = MarkdownOptions::default()
            .apply_overrides(&overrides)
            .unwrap();
        assert!(options.extension_enabled("fenced_code_blocks"));
        assert!(
            MarkdownOptions::default()
                .apply_overrides(&[crate::registry::ExtensionOverride {
                    name: "not-real".into(),
                    enabled: true
                }])
                .is_err()
        );
    }

    #[test]
    fn native_html_divs_become_nested_div_blocks() {
        let parsed = parse(
            "<div id=\"section\" class=\"box lead\" data-x=\"y\">\ninside\n<div class=\"nested\">\nchild\n</div>\n</div>\n",
            &MarkdownOptions::default(),
        )
        .unwrap();
        assert!(
            matches!(&parsed.document.blocks[0], Block::Div(attr, content)
            if attr.identifier == "section" && attr.classes == ["box", "lead"] && attr.key_values == [("data-x".into(), "y".into())]
                && matches!(&content[1], Block::Div(inner, _) if inner.classes == ["nested"]))
        );

        let options = MarkdownOptions::default()
            .apply_overrides(&[crate::registry::ExtensionOverride {
                name: "native_divs".into(),
                enabled: false,
            }])
            .unwrap();
        let parsed = parse("<div>\nraw\n</div>\n", &options).unwrap();
        assert!(
            matches!(&parsed.document.blocks[0], Block::RawBlock(format, _) if format == "html")
        );
        let parsed = parse("<div>\nfirst\n\nsecond\n</div>\n", &options).unwrap();
        assert!(matches!(
            parsed.document.blocks.as_slice(),
            [
                Block::RawBlock(_, _),
                Block::Para(_),
                Block::Plain(_),
                Block::RawBlock(_, _)
            ]
        ));
    }

    #[test]
    fn block_syntax_switches_off_with_its_extension() {
        let cases = [
            ("fenced_code_blocks", "~~~\ncode\n~~~\n", 0),
            ("fenced_divs", "::: {.box}\ntext\n:::\n", 1),
            ("native_divs", "<div>\ntext\n</div>\n", 1),
            ("definition_lists", "Term\n: definition\n", 2),
            ("pipe_tables", "| A | B |\n|---|---|\n| a | b |\n", 3),
            ("grid_tables", "+---+\n| x |\n+---+\n", 3),
            ("simple_tables", "A   B\n--- ---\na   b\n", 3),
            ("line_blocks", "| line\n", 4),
        ];
        for (extension, source, block_kind) in cases {
            let options = MarkdownOptions::default()
                .apply_overrides(&[crate::registry::ExtensionOverride {
                    name: extension.into(),
                    enabled: false,
                }])
                .unwrap();
            let parsed = parse(source, &options).unwrap();
            assert!(
                parsed.document.blocks.iter().all(|block| match block_kind {
                    0 => !matches!(block, Block::CodeBlock(_, _)),
                    1 => !matches!(block, Block::Div(_, _)),
                    2 => !matches!(block, Block::DefinitionList(_)),
                    3 => !matches!(block, Block::Table(_)),
                    4 => !matches!(block, Block::LineBlock(_)),
                    _ => unreachable!(),
                }),
                "{extension} remained active"
            );
        }

        let options = MarkdownOptions::default()
            .apply_overrides(&[crate::registry::ExtensionOverride {
                name: "multiline_tables".into(),
                enabled: false,
            }])
            .unwrap();
        let parsed = parse(
            "--------------------\n A   B\n--- ---\na   b\n--------------------\n",
            &options,
        )
        .unwrap();
        assert!(matches!(
            parsed.document.blocks.as_slice(),
            [Block::Table(_), Block::Header(2, _, _)]
        ));

        let options = MarkdownOptions::default()
            .apply_overrides(&[crate::registry::ExtensionOverride {
                name: "fenced_code_attributes".into(),
                enabled: false,
            }])
            .unwrap();
        let parsed = parse("```rust {.checked}\ncode\n```\n", &options).unwrap();
        assert!(matches!(&parsed.document.blocks[..],
            [Block::Para(inlines)] if inlines == &[Inline::Code(folio_core::model::Attr::empty(), "rust {.checked} code".into())]));

        let options = MarkdownOptions::default()
            .apply_overrides(&[crate::registry::ExtensionOverride {
                name: "startnum".into(),
                enabled: false,
            }])
            .unwrap();
        let parsed = parse("3. three\n4. four\n", &options).unwrap();
        assert!(
            matches!(&parsed.document.blocks[0], Block::OrderedList(attrs, _) if attrs.start == 1)
        );
    }

    #[test]
    fn raw_html_and_tex_blocks_follow_extension_state() {
        let parsed = parse(
            "<script>\nraw\n</script>\n\n\\begin{verbatim}\nraw tex\n\\end{verbatim}\n",
            &MarkdownOptions::default(),
        )
        .unwrap();
        assert!(
            matches!(&parsed.document.blocks[0], Block::RawBlock(format, text) if format == "html" && text == "<script>\nraw\n</script>")
        );
        assert!(
            matches!(&parsed.document.blocks[1], Block::RawBlock(format, text) if format == "tex" && text == "\\begin{verbatim}\nraw tex\n\\end{verbatim}")
        );
        let math = blocks("\\begin{equation}\nx = 1\n\\end{equation}\n");
        assert!(matches!(math.as_slice(), [Block::Para(_)]));

        let overrides = [
            crate::registry::ExtensionOverride {
                name: "raw_html".into(),
                enabled: false,
            },
            crate::registry::ExtensionOverride {
                name: "native_divs".into(),
                enabled: false,
            },
            crate::registry::ExtensionOverride {
                name: "raw_tex".into(),
                enabled: false,
            },
        ];
        let options = MarkdownOptions::default()
            .apply_overrides(&overrides)
            .unwrap();
        let parsed = parse(
            "<script>raw</script>\n\n\\begin{equation}x\\end{equation}\n",
            &options,
        )
        .unwrap();
        assert!(
            parsed
                .document
                .blocks
                .iter()
                .all(|block| !matches!(block, Block::RawBlock(_, _)))
        );
    }

    #[test]
    fn block_interruptions_follow_extension_state() {
        let defaults = blocks("prose\n# Not a default heading interruption\n");
        assert_eq!(defaults.len(), 1);
        let overrides = [crate::registry::ExtensionOverride {
            name: "blank_before_header".into(),
            enabled: false,
        }];
        let options = MarkdownOptions::default()
            .apply_overrides(&overrides)
            .unwrap();
        let parsed = parse("prose\n# Heading\n", &options).unwrap();
        assert!(matches!(
            parsed.document.blocks.as_slice(),
            [Block::Para(_), Block::Header(1, _, _)]
        ));

        let defaults = blocks("prose\n- not a default list interruption\n");
        assert_eq!(defaults.len(), 1);
        let options = MarkdownOptions::default();
        let parsed = parse("prose\n\n- list\n", &options).unwrap();
        assert!(matches!(parsed.document.blocks[1], Block::BulletList(_)));

        let options = MarkdownOptions::default()
            .apply_overrides(&[
                crate::registry::ExtensionOverride {
                    name: "lists_without_preceding_blankline".into(),
                    enabled: true,
                },
                crate::registry::ExtensionOverride {
                    name: "blank_before_blockquote".into(),
                    enabled: false,
                },
            ])
            .unwrap();
        let parsed = parse("prose\n- list\n> quote\n", &options).unwrap();
        assert!(matches!(
            parsed.document.blocks.as_slice(),
            [Block::Para(_), Block::BulletList(_), Block::BlockQuote(_)]
        ));
    }

    #[test]
    fn large_flat_input_keeps_all_blocks_without_recursion() {
        let mut source = String::with_capacity(160_000);
        for index in 0..10_000 {
            source.push_str("paragraph ");
            source.push_str(&index.to_string());
            source.push_str("\n\n");
        }
        let parsed = parse(&source, &MarkdownOptions::default()).unwrap();
        assert_eq!(parsed.document.blocks.len(), 10_000);
    }

    #[test]
    fn malformed_metadata_and_nesting_budget_are_reported() {
        let error = parse(
            "---\ntitle missing colon\n---\n",
            &MarkdownOptions::default(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("line 2"));
        let options = MarkdownOptions {
            max_depth: 1,
            ..MarkdownOptions::default()
        };
        let error: MarkdownError = parse("> > nested\n", &options).unwrap_err();
        assert!(error.message.contains("nesting limit"));
    }
}
