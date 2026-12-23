//! Reader from Jira wiki markup into the Pandoc-compatible document model.
use super::dialect::{
    JiraBlock, JiraCell, JiraInline, LinkKind, ListStyle, Parameter, Style, parse_document,
};
use super::entities;
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, ListAttributes,
    ListNumberDelimiter, ListNumberStyle, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use folio_core::resource::ConversionContext;

pub const MAX_SOURCE_BYTES: usize = 128 * 1024 * 1024;

pub struct JiraReader;

impl Reader for JiraReader {
    /// `east_asian_line_breaks` only drops soft breaks; Jira newlines are hard
    /// breaks, so the extension is accepted and has no effect (as in Pandoc).
    fn supports_extension(&self, name: &str) -> bool {
        name == "east_asian_line_breaks"
    }

    /// Images stay references in the AST; `data:` URIs are additionally
    /// decoded into the document's media store under the conversion quotas.
    fn read(
        &self,
        source: &[u8],
        _options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let source = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("jira", format!("input is not UTF-8: {error}")))?;
        let mut document =
            read_with_options(source, _options).map_err(|error| FormatError::new("jira", error))?;
        crate::md::media::resolve_embedded_images(&mut document, context, "jira")?;
        Ok(document)
    }
}

/// Read Jira wiki markup. Like Pandoc, content after the first block that
/// cannot be parsed is dropped rather than reported as an error.
pub fn read(source: &str) -> Document {
    read_with_options(source, &FormatOptions::default()).unwrap_or_else(|_| {
        // Keep this legacy infallible helper panic-free on oversized input;
        // the fallible Reader adapter enforces the documented source limit.
        let blocks = parse_document(source.strip_prefix('\u{FEFF}').unwrap_or(source), false)
            .unwrap_or_default();
        Document {
            api_version: vec![1, 23, 1, 2],
            blocks: convert_blocks(&blocks),
            ..Document::empty()
        }
    })
}

/// Read Jira markup after applying Pandoc's bounded tab normalization.
pub fn read_with_options(source: &str, options: &FormatOptions) -> Result<Document, String> {
    let source = normalize_tabs(source, options.preserve_tabs, options.tab_stop.unwrap_or(4))?;
    let blocks = parse_document(
        source.strip_prefix('\u{FEFF}').unwrap_or(&source),
        options.preserve_tabs,
    )?;
    Ok(Document {
        api_version: vec![1, 23, 1, 2],
        blocks: convert_blocks(&blocks),
        ..Document::empty()
    })
}

fn normalize_tabs(source: &str, preserve_tabs: bool, tab_stop: usize) -> Result<String, String> {
    if tab_stop == 0 {
        return Err("tab stop must be greater than zero".into());
    }
    if source.len() > MAX_SOURCE_BYTES {
        return Err("input exceeds the 128 MiB Jira reader limit".into());
    }
    let body = source.strip_prefix('\u{FEFF}').unwrap_or(source);
    let mut normalized = String::with_capacity(source.len().min(MAX_SOURCE_BYTES));
    if body.len() != source.len() {
        normalized.push('\u{FEFF}');
    }
    let mut column = 0usize;
    for ch in body.chars() {
        if ch == '\r' {
            continue;
        }
        let extra = if ch == '\t' && !preserve_tabs {
            tab_stop - column % tab_stop
        } else {
            ch.len_utf8()
        };
        if normalized.len().saturating_add(extra) > MAX_SOURCE_BYTES {
            return Err("normalized input exceeds the 128 MiB Jira reader limit".into());
        }
        if ch == '\t' && !preserve_tabs {
            normalized.extend(std::iter::repeat_n(' ', extra));
            column = column.saturating_add(extra);
        } else {
            normalized.push(ch);
            if ch == '\n' {
                column = 0;
            } else {
                column = column.saturating_add(1);
            }
        }
    }
    Ok(normalized)
}

fn convert_blocks(blocks: &[JiraBlock]) -> Vec<Block> {
    blocks.iter().map(convert_block).collect()
}

fn convert_block(block: &JiraBlock) -> Block {
    match block {
        JiraBlock::Para(inlines) => Block::Para(convert_inlines(inlines)),
        JiraBlock::Header(level, inlines) => {
            Block::Header(*level, Attr::empty(), convert_inlines(inlines))
        }
        JiraBlock::HorizontalRule => Block::HorizontalRule,
        JiraBlock::List(style, items) => {
            let items = items.iter().map(|item| convert_blocks(item)).collect();
            if *style == ListStyle::Enumeration {
                Block::OrderedList(
                    ListAttributes {
                        start: 1,
                        style: ListNumberStyle::DefaultStyle,
                        delimiter: ListNumberDelimiter::DefaultDelim,
                    },
                    items,
                )
            } else {
                Block::BulletList(items)
            }
        }
        JiraBlock::Table(rows) => convert_table(rows),
        JiraBlock::BlockQuote(blocks) => Block::BlockQuote(convert_blocks(blocks)),
        JiraBlock::Code {
            language,
            parameters,
            text,
        } => {
            let language = if language.is_empty() {
                "java"
            } else {
                language
            };
            Block::CodeBlock(
                Attr {
                    identifier: String::new(),
                    classes: vec![language.to_owned()],
                    key_values: key_values(parameters),
                },
                text.clone(),
            )
        }
        JiraBlock::NoFormat { parameters, text } => Block::CodeBlock(
            Attr {
                identifier: String::new(),
                classes: Vec::new(),
                key_values: key_values(parameters),
            },
            text.clone(),
        ),
        JiraBlock::Panel { parameters, blocks } => {
            let mut content = Vec::new();
            let mut attributes = Vec::new();
            for parameter in parameters {
                if parameter.key == "title" {
                    content.push(Block::Div(
                        Attr {
                            identifier: String::new(),
                            classes: vec!["panelheader".into()],
                            key_values: Vec::new(),
                        },
                        vec![Block::Plain(vec![Inline::Strong(text_inlines(
                            &parameter.value,
                        ))])],
                    ));
                } else {
                    attributes.push((parameter.key.clone(), parameter.value.clone()));
                }
            }
            content.extend(convert_blocks(blocks));
            Block::Div(
                Attr {
                    identifier: String::new(),
                    classes: vec!["panel".into()],
                    key_values: attributes,
                },
                content,
            )
        }
        JiraBlock::Color { name, blocks } => Block::Div(
            Attr {
                identifier: String::new(),
                classes: Vec::new(),
                key_values: vec![("color".into(), name.clone())],
            },
            convert_blocks(blocks),
        ),
    }
}

fn key_values(parameters: &[Parameter]) -> Vec<(String, String)> {
    parameters
        .iter()
        .map(|parameter| (parameter.key.clone(), parameter.value.clone()))
        .collect()
}

/// A header row is used only when every cell of the first row is a header cell;
/// short rows are padded with empty cells to the widest row.
fn convert_table(rows: &[Vec<JiraCell>]) -> Block {
    let is_header_row =
        |row: &Vec<JiraCell>| row.iter().all(|cell| matches!(cell, JiraCell::Header(_)));
    let (head, body) = match rows.split_first() {
        Some((first, rest)) if is_header_row(first) => (Some(first), rest),
        _ => (None, rows),
    };
    let columns = head
        .into_iter()
        .chain(body)
        .map(Vec::len)
        .max()
        .unwrap_or(0);
    let row = |cells: &Vec<JiraCell>| Row {
        attr: Attr::empty(),
        cells: cells
            .iter()
            .map(|cell| {
                let (JiraCell::Header(blocks) | JiraCell::Body(blocks)) = cell;
                table_cell(convert_blocks(blocks))
            })
            .chain(std::iter::repeat_with(|| table_cell(Vec::new())))
            .take(crate::table_fill::row_width(cells.len(), columns))
            .collect(),
    };
    Block::Table(Box::new(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: vec![
            ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            };
            columns
        ],
        head: TableHead {
            attr: Attr::empty(),
            rows: head.map(row).into_iter().collect(),
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: body.iter().map(row).collect(),
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    }))
}

fn table_cell(blocks: Vec<Block>) -> Cell {
    Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks,
    }
}

/// Pandoc's builder concatenation: adjacent strings and same-styled spans
/// merge, and spaces collapse into neighboring breaks.
#[derive(Default)]
struct Inlines(Vec<Inline>);

impl Inlines {
    fn push(&mut self, inline: Inline) {
        let Some(last) = self.0.pop() else {
            self.0.push(inline);
            return;
        };
        let merged = match (last, inline) {
            (Inline::Space, Inline::Space) => Inline::Space,
            (Inline::Str(mut left), Inline::Str(right)) => {
                left.push_str(&right);
                Inline::Str(left)
            }
            (Inline::Emph(mut left), Inline::Emph(right)) => {
                left.extend(right);
                Inline::Emph(left)
            }
            (Inline::Underline(mut left), Inline::Underline(right)) => {
                left.extend(right);
                Inline::Underline(left)
            }
            (Inline::Strong(mut left), Inline::Strong(right)) => {
                left.extend(right);
                Inline::Strong(left)
            }
            (Inline::Subscript(mut left), Inline::Subscript(right)) => {
                left.extend(right);
                Inline::Subscript(left)
            }
            (Inline::Superscript(mut left), Inline::Superscript(right)) => {
                left.extend(right);
                Inline::Superscript(left)
            }
            (Inline::Strikeout(mut left), Inline::Strikeout(right)) => {
                left.extend(right);
                Inline::Strikeout(left)
            }
            (Inline::Space, Inline::LineBreak) | (Inline::LineBreak, Inline::Space) => {
                Inline::LineBreak
            }
            (last, inline) => {
                self.0.push(last);
                inline
            }
        };
        self.0.push(merged);
    }

    /// Append an already-built sequence; only its first element can merge.
    fn append(&mut self, inlines: Vec<Inline>) {
        let mut inlines = inlines.into_iter();
        if let Some(first) = inlines.next() {
            self.push(first);
        }
        self.0.extend(inlines);
    }
}

fn convert_inlines(inlines: &[JiraInline]) -> Vec<Inline> {
    let mut out = Inlines::default();
    for inline in inlines {
        out.append(convert_inline(inline));
    }
    out.0
}

fn convert_inline(inline: &JiraInline) -> Vec<Inline> {
    let single = match inline {
        JiraInline::Str(text) => Inline::Str(text.clone()),
        JiraInline::Space => Inline::Space,
        JiraInline::Linebreak => Inline::LineBreak,
        JiraInline::SpecialChar(c) => Inline::Str(c.to_string()),
        JiraInline::Emoji(text) => Inline::Str((*text).to_owned()),
        JiraInline::Entity(name) => {
            Inline::Str(entities::decode(name).unwrap_or_else(|| format!("&{name};")))
        }
        JiraInline::Anchor(name) => Inline::Span(
            Attr {
                identifier: name.clone(),
                classes: Vec::new(),
                key_values: Vec::new(),
            },
            Vec::new(),
        ),
        JiraInline::Styled(style, content) => {
            let content = convert_inlines(content);
            match style {
                Style::Emphasis => Inline::Emph(content),
                Style::Insert => Inline::Underline(content),
                Style::Strikeout => Inline::Strikeout(content),
                Style::Strong => Inline::Strong(content),
                Style::Subscript => Inline::Subscript(content),
                Style::Superscript => Inline::Superscript(content),
            }
        }
        JiraInline::Monospaced(content) => {
            Inline::Code(Attr::empty(), stringify(&convert_inlines(content)))
        }
        JiraInline::Citation(content) => {
            return vec![
                Inline::Str("\u{2014}".into()),
                Inline::Space,
                Inline::Emph(convert_inlines(content)),
            ];
        }
        JiraInline::ColorInline(name, content) => Inline::Span(
            Attr {
                identifier: String::new(),
                classes: Vec::new(),
                key_values: vec![("color".into(), name.clone())],
            },
            convert_inlines(content),
        ),
        JiraInline::AutoLink(url) => Inline::Link(
            Attr::empty(),
            vec![Inline::Str(url.clone())],
            Target {
                url: url.clone(),
                title: String::new(),
            },
        ),
        JiraInline::Image { parameters, source } => {
            let mut title = String::new();
            let mut attr = Attr::empty();
            for parameter in parameters {
                match parameter.key.as_str() {
                    "title" => title = parameter.value.clone(),
                    "thumbnail" => attr.classes.push("thumbnail".into()),
                    _ => attr
                        .key_values
                        .push((parameter.key.clone(), parameter.value.clone())),
                }
            }
            Inline::Image(
                attr,
                Vec::new(),
                Target {
                    url: source.clone(),
                    title,
                },
            )
        }
        JiraInline::Link {
            kind,
            label,
            target,
        } => convert_link(*kind, label, target),
    };
    vec![single]
}

/// The visible label defaults to the written target; the link target itself
/// is never derived from the label.
fn convert_link(kind: LinkKind, label: &[JiraInline], target: &str) -> Inline {
    let target = if kind == LinkKind::User {
        format!("~{target}")
    } else {
        target.to_owned()
    };
    let label = if label.is_empty() {
        vec![Inline::Str(target.clone())]
    } else {
        convert_inlines(label)
    };
    let (url, class) = match kind {
        LinkKind::External => (target, None),
        LinkKind::Email => (format!("mailto:{target}"), None),
        LinkKind::Attachment => (target, Some("attachment")),
        LinkKind::User => (target, Some("user-account")),
        LinkKind::SmartCard => (target, Some("smart-card")),
        LinkKind::SmartLink => (target, Some("smart-link")),
    };
    Inline::Link(
        Attr {
            identifier: String::new(),
            classes: class.map(str::to_owned).into_iter().collect(),
            key_values: Vec::new(),
        },
        label,
        Target {
            url,
            title: String::new(),
        },
    )
}

/// Pandoc's `text` builder: words become strings and whitespace runs spaces.
fn text_inlines(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut in_space = false;
    for c in text.chars() {
        if matches!(c, ' ' | '\t' | '\r' | '\n') {
            if !word.is_empty() {
                out.push(Inline::Str(std::mem::take(&mut word)));
            }
            if !in_space {
                out.push(if c == '\n' || c == '\r' {
                    Inline::SoftBreak
                } else {
                    Inline::Space
                });
            } else if (c == '\n' || c == '\r')
                && let Some(last) = out.last_mut()
            {
                *last = Inline::SoftBreak;
            }
            in_space = true;
        } else {
            word.push(c);
            in_space = false;
        }
    }
    if !word.is_empty() {
        out.push(Inline::Str(word));
    }
    out
}

fn stringify(inlines: &[Inline]) -> String {
    let mut out = String::new();
    stringify_into(inlines, &mut out);
    out
}

fn stringify_into(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                out.push_str(text);
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _) => stringify_into(children, out),
            Inline::RawInline(_, _) | Inline::Note(_) => {}
        }
    }
}
