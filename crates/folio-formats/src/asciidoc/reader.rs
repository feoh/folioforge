//! Bounded native AsciiDoc reader backed by the parser-only `acdc-parser` crate.
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, ListAttributes,
    ListNumberDelimiter, ListNumberStyle, MathType, MediaReference, MetaValue, Row, Table,
    TableBody, TableFoot, TableHead, Target,
};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Maximum size of a primary AsciiDoc source, before reader expansion.
pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;
const MAX_INCLUDE_DEPTH: usize = 16;
const MAX_EXPANDED_BYTES: usize = 16 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const ESCAPED_ATTRIBUTE_OPEN: char = '\u{e000}';
const ESCAPED_ATTRIBUTE_CLOSE: char = '\u{e001}';
const TAB_INDENTED_ROLE: &str = "folioforge-tab-indented-internal";
const EXTENSIONS: &[&str] = &[
    "ascii_identifiers",
    "auto_identifiers",
    "east_asian_line_breaks",
    "gfm_auto_identifiers",
];

pub struct AsciiDocReader;

fn normalize_tabs(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<Cow<'_, str>, FormatError> {
    normalize_tabs_bounded(source, tab_stop, preserve_tabs, MAX_SOURCE_BYTES)
}

fn normalize_tabs_bounded(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
    limit: usize,
) -> Result<Cow<'_, str>, FormatError> {
    if tab_stop == 0 {
        return Err(FormatError::new(
            "asciidoc",
            "tab stop must be greater than zero",
        ));
    }
    let source = preprocess_tab_indentation(source, preserve_tabs, limit)?;
    if !source.contains('\r') && !source.contains('\t') && !source.starts_with('\u{feff}') {
        return Ok(source);
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(&source);
    let mut normalized = String::with_capacity(source.len());
    let mut column = 0usize;
    for ch in source.chars() {
        if ch == '\r' {
            continue;
        }
        if ch == '\t' && !preserve_tabs {
            let spaces = tab_stop - column % tab_stop;
            if normalized.len().saturating_add(spaces) > limit {
                return Err(FormatError::new(
                    "asciidoc",
                    format!("expanded source exceeds the {}", reader_limit(limit)),
                ));
            }
            normalized.extend(std::iter::repeat_n(' ', spaces));
            column = column.saturating_add(spaces);
        } else {
            if normalized.len().saturating_add(ch.len_utf8()) > limit {
                return Err(FormatError::new(
                    "asciidoc",
                    format!("normalized source exceeds the {}", reader_limit(limit)),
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
    Ok(Cow::Owned(normalized))
}

fn reader_limit(limit: usize) -> String {
    if limit == MAX_SOURCE_BYTES {
        "1 MiB reader limit".to_owned()
    } else {
        format!("{limit} byte reader limit")
    }
}

fn preprocess_tab_indentation(
    source: &str,
    preserve_tabs: bool,
    limit: usize,
) -> Result<Cow<'_, str>, FormatError> {
    if !source.contains('\t') {
        return Ok(Cow::Borrowed(source));
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut output = String::with_capacity(source.len());
    let mut lines = source.split_inclusive('\n').peekable();
    let mut in_delimited_block = false;
    let mut previous_blank_or_delimiter = true;
    while let Some(line) = lines.next() {
        let trimmed = line.trim_end_matches(['\r', '\n']).trim();
        if is_delimiter(trimmed) {
            in_delimited_block = !in_delimited_block;
            output.push_str(line);
            previous_blank_or_delimiter = !in_delimited_block;
            continue;
        }
        if in_delimited_block || !line.starts_with('\t') {
            output.push_str(line);
            previous_blank_or_delimiter = trimmed.is_empty();
            continue;
        }
        if preserve_tabs || !previous_blank_or_delimiter {
            output.push_str(line.trim_start_matches('\t'));
            previous_blank_or_delimiter = trimmed.is_empty();
            continue;
        }
        if !output.is_empty() && !output.ends_with("\n\n") {
            output.push('\n');
        }
        output.push_str("[.");
        output.push_str(TAB_INDENTED_ROLE);
        output.push_str("]\n....\n");
        output.push_str(line.trim_start_matches('\t'));
        if !line.ends_with('\n') {
            output.push('\n');
        }
        while lines.peek().is_some_and(|next| next.starts_with('\t')) {
            let next = lines.next().expect("peeked line exists");
            output.push_str(next.trim_start_matches('\t'));
            if !next.ends_with('\n') {
                output.push('\n');
            }
        }
        output.push_str("....\n\n");
        previous_blank_or_delimiter = true;
    }
    if output.len() > limit {
        return Err(FormatError::new(
            "asciidoc",
            format!("normalized source exceeds the {}", reader_limit(limit)),
        ));
    }
    Ok(Cow::Owned(output))
}

impl Reader for AsciiDocReader {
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
            return Err(FormatError::new(
                "asciidoc",
                "source exceeds the 1 MiB reader limit",
            ));
        }
        let source = std::str::from_utf8(source).map_err(|error| {
            FormatError::new("asciidoc", format!("input is not valid UTF-8: {error}"))
        })?;
        if source.contains(TAB_INDENTED_ROLE) {
            return Err(FormatError::new(
                "asciidoc",
                "input contains a reserved internal tab-indentation marker",
            ));
        }
        let normalized_source =
            normalize_tabs(source, options.tab_stop.unwrap_or(4), options.preserve_tabs)?;
        let source = normalized_source.as_ref();
        check_extensions(options)?;
        let mut east_asian_line_breaks = false;
        for extension in &options.extensions {
            match extension.name.as_str() {
                "east_asian_line_breaks" => east_asian_line_breaks = extension.enabled,
                "auto_identifiers" | "ascii_identifiers" | "gfm_auto_identifiers" => {}
                name => {
                    return Err(FormatError::new(
                        "asciidoc",
                        format!("unknown extension {name:?}"),
                    ));
                }
            }
        }
        if source.contains(ESCAPED_ATTRIBUTE_OPEN) || source.contains(ESCAPED_ATTRIBUTE_CLOSE) {
            return Err(FormatError::new(
                "asciidoc",
                "input contains reserved internal marker characters",
            ));
        }
        let protected = protect_escaped_attribute_refs(source)?;
        let expansion = expand_includes(&protected, options.tab_stop.unwrap_or(4), context)?;
        if expansion.text.len() > MAX_EXPANDED_BYTES {
            return Err(FormatError::new(
                "asciidoc",
                "expanded source exceeds the 16 MiB reader limit",
            ));
        }
        reject_unsupported_preprocessor(&expansion.text)?;
        let parser_options = acdc_parser::Options::builder()
            .with_safe_mode(acdc_parser::SafeMode::Secure)
            .build();
        let parsed = acdc_parser::parse(&expansion.text, &parser_options).map_err(|error| {
            FormatError::new("asciidoc", format!("AsciiDoc parse failed: {error}"))
        })?;
        let mut state = ReaderState {
            used_identifiers: HashSet::new(),
            context,
            media: folio_core::model::MediaStore::default(),
            media_references: Vec::new(),
            included_paths: expansion.paths,
        };
        let metadata = map_metadata(&parsed, &expansion.text)?;
        let mut blocks = state.blocks(&parsed.blocks, 0)?;
        if east_asian_line_breaks {
            crate::vimwiki::east_asian_blocks(&mut blocks);
        }
        restore_escaped_attributes(&mut blocks);
        let document = Document {
            api_version: vec![1, 23, 1, 2],
            metadata,
            blocks,
            media_references: state.media_references,
            media: state.media,
            ..Document::empty()
        };
        if let Some(diagnostic) = state
            .context
            .validate_document(&document)
            .into_iter()
            .next()
        {
            return Err(FormatError::new("asciidoc", diagnostic.to_string()));
        }
        Ok(document)
    }
}

/// Pandoc lists the identifier extensions for AsciiDoc but they change nothing.
fn check_extensions(options: &FormatOptions) -> Result<(), FormatError> {
    const KNOWN: &[&str] = &[
        "auto_identifiers",
        "gfm_auto_identifiers",
        "ascii_identifiers",
        "east_asian_line_breaks",
    ];
    for extension in &options.extensions {
        if !KNOWN.contains(&extension.name.as_str()) {
            return Err(FormatError::new(
                "asciidoc",
                format!("unknown extension {:?}", extension.name),
            ));
        }
    }
    Ok(())
}

struct ReaderState<'a> {
    used_identifiers: HashSet<String>,
    context: &'a mut ConversionContext,
    media: folio_core::model::MediaStore,
    media_references: Vec<MediaReference>,
    included_paths: Vec<String>,
}

impl ReaderState<'_> {
    fn blocks(
        &mut self,
        source: &[acdc_parser::Block],
        depth: usize,
    ) -> Result<Vec<Block>, FormatError> {
        if depth > MAX_DEPTH {
            return Err(FormatError::new(
                "asciidoc",
                "document nesting exceeds the 64-level reader limit",
            ));
        }
        let mut blocks = Vec::new();
        for block in source {
            blocks.extend(self.block(block, depth + 1)?);
        }
        Ok(blocks)
    }

    fn block(
        &mut self,
        source: &acdc_parser::Block,
        depth: usize,
    ) -> Result<Vec<Block>, FormatError> {
        use acdc_parser::Block as A;
        match source {
            A::Section(section) => {
                let title = self.inlines(&section.title)?;
                let id = section
                    .metadata
                    .id
                    .as_ref()
                    .or_else(|| section.metadata.anchors.first())
                    .map(|anchor| anchor.id.clone())
                    .unwrap_or_else(|| self.section_identifier(&title));
                let mut blocks = vec![Block::Header(
                    i64::from(section.level),
                    Attr {
                        identifier: id,
                        ..attributes(&section.metadata)
                    },
                    title,
                )];
                blocks.extend(self.blocks(&section.content, depth)?);
                Ok(blocks)
            }
            A::DiscreteHeader(header) => Ok(vec![Block::Header(
                i64::from(header.level),
                attributes(&header.metadata),
                self.inlines(&header.title)?,
            )]),
            A::Paragraph(paragraph) => {
                let content = self.inlines(&paragraph.content)?;
                let mut blocks = if content.is_empty() {
                    Vec::new()
                } else {
                    vec![Block::Para(content)]
                };
                if !paragraph.title.is_empty() {
                    blocks.insert(0, title_block(self.inlines(&paragraph.title)?));
                    return Ok(vec![Block::Div(Attr::empty(), blocks)]);
                }
                Ok(blocks)
            }
            A::DelimitedBlock(block) => {
                let mut blocks = self.delimited(block, depth)?;
                if !block.title.is_empty() {
                    let title = self.inlines(&block.title)?;
                    if let [Block::Table(table)] = blocks.as_mut_slice() {
                        table.caption = Caption {
                            short: None,
                            long: vec![Block::Plain(title)],
                        };
                        Ok(blocks)
                    } else {
                        blocks.insert(0, title_block(title));
                        Ok(vec![Block::Div(Attr::empty(), blocks)])
                    }
                } else {
                    Ok(blocks)
                }
            }
            A::TableOfContents(_) | A::DocumentAttribute(_) | A::Comment(_) => Ok(Vec::new()),
            A::ThematicBreak(_) | A::PageBreak(_) => Ok(vec![Block::HorizontalRule]),
            A::Image(image) => Ok(vec![self.figure(image)?]),
            A::UnorderedList(list) => self.unordered_list(list, depth),
            A::OrderedList(list) => self.ordered_list(list, depth),
            A::DescriptionList(list) => self.description_list(list, depth),
            A::Admonition(admonition) => {
                let class = admonition.variant.to_string();
                let title = if admonition.title.is_empty() {
                    let mut letters = class.chars();
                    let label = letters
                        .next()
                        .map(|first| first.to_uppercase().chain(letters).collect())
                        .unwrap_or_default();
                    vec![Inline::Str(label)]
                } else {
                    self.inlines(&admonition.title)?
                };
                let heading = Attr {
                    classes: vec!["title".to_owned()],
                    ..Attr::empty()
                };
                let mut contents = vec![Block::Div(heading, vec![Block::Para(title)])];
                contents.extend(self.blocks(&admonition.blocks, depth)?);
                Ok(vec![Block::Div(
                    Attr {
                        classes: vec![class],
                        ..attributes(&admonition.metadata)
                    },
                    contents,
                )])
            }
            A::CalloutList(_) => Err(unsupported("callout lists")),
            A::Audio(_) | A::Video(_) => Err(unsupported("audio/video blocks")),
            _ => Err(unsupported("unknown block type")),
        }
    }

    fn delimited(
        &mut self,
        block: &acdc_parser::DelimitedBlock,
        depth: usize,
    ) -> Result<Vec<Block>, FormatError> {
        use acdc_parser::DelimitedBlockType as D;
        let attr = attributes(&block.metadata);
        let output = match &block.inner {
            D::DelimitedListing(inlines) | D::DelimitedLiteral(inlines) => {
                let mut text = verbatim(inlines)?;
                if block
                    .metadata
                    .roles
                    .iter()
                    .any(|role| role == TAB_INDENTED_ROLE)
                {
                    text.push('\n');
                }
                let classes = block
                    .metadata
                    .attributes
                    .get_string("language")
                    .or_else(|| block.metadata.positional_attributes.first().cloned())
                    .or_else(|| {
                        block
                            .metadata
                            .attributes
                            .iter()
                            .next()
                            .map(|(name, _)| name.clone())
                    })
                    .into_iter()
                    .collect();
                let code_attr = Attr {
                    identifier: attr.identifier,
                    classes,
                    key_values: Vec::new(),
                };
                vec![Block::CodeBlock(code_attr, text)]
            }
            D::DelimitedExample(blocks) => {
                if let Some(marker) = block
                    .metadata
                    .roles
                    .iter()
                    .find_map(|role| role.strip_prefix("folioforgeincluded"))
                {
                    let index = marker
                        .parse::<usize>()
                        .map_err(|_| unsupported("include marker"))?;
                    let path = self
                        .included_paths
                        .get(index)
                        .ok_or_else(|| unsupported("include marker"))?
                        .clone();
                    vec![Block::Div(
                        Attr {
                            classes: vec!["included".to_owned()],
                            key_values: vec![("path".to_owned(), path)],
                            ..Attr::empty()
                        },
                        self.blocks(blocks, depth)?,
                    )]
                } else {
                    vec![Block::Div(
                        Attr {
                            classes: vec!["example".to_owned()],
                            ..attr
                        },
                        self.blocks(blocks, depth)?,
                    )]
                }
            }
            D::DelimitedOpen(blocks) => {
                if let Some(marker) = block
                    .metadata
                    .roles
                    .iter()
                    .find_map(|role| role.strip_prefix("folioforgeincluded"))
                {
                    let index = marker
                        .parse::<usize>()
                        .map_err(|_| unsupported("include marker"))?;
                    let path = self
                        .included_paths
                        .get(index)
                        .ok_or_else(|| unsupported("include marker"))?
                        .clone();
                    let inner = self.blocks(blocks, depth)?;
                    vec![Block::Div(
                        Attr {
                            classes: vec!["included".to_owned()],
                            key_values: vec![("path".to_owned(), path)],
                            ..Attr::empty()
                        },
                        inner,
                    )]
                } else {
                    self.blocks(blocks, depth)?
                }
            }
            D::DelimitedSidebar(blocks) => vec![Block::Div(
                Attr {
                    classes: vec!["sidebar".to_owned()],
                    ..attr
                },
                self.blocks(blocks, depth)?,
            )],
            D::DelimitedQuote(blocks) => {
                let mut contents = self.blocks(blocks, depth)?;
                contents.extend(self.attribution(&block.metadata)?);
                vec![Block::BlockQuote(contents)]
            }
            D::DelimitedTable(table) => {
                let mut parsed = self.table(table, depth)?;
                if let Some(columns) = block.metadata.attributes.get_string("cols") {
                    for (column, spec) in parsed.columns.iter_mut().zip(column_specs(&columns)) {
                        *column = spec;
                    }
                }
                vec![Block::Table(Box::new(parsed))]
            }
            D::DelimitedStem(stem) => vec![Block::Para(vec![Inline::Math(
                if block.delimiter == "$$$" {
                    MathType::DisplayMath
                } else {
                    MathType::InlineMath
                },
                stem.content.clone(),
            )])],
            D::DelimitedComment(_) => Vec::new(),
            D::DelimitedPass(_) => return Err(unsupported("passthrough blocks")),
            D::DelimitedVerse(inlines) => vec![Block::LineBlock(vec![self.inlines(inlines)?])],
            _ => return Err(unsupported("unknown delimited block type")),
        };
        Ok(output)
    }

    fn unordered_list(
        &mut self,
        list: &acdc_parser::UnorderedList,
        depth: usize,
    ) -> Result<Vec<Block>, FormatError> {
        let mut items = Vec::new();
        for item in &list.items {
            let mut blocks = Vec::new();
            let principal = self.inlines(&item.principal)?;
            if !principal.is_empty() {
                blocks.push(Block::Para(principal));
            }
            blocks.extend(self.blocks(&item.blocks, depth + 1)?);
            items.push(blocks);
        }
        let blocks = vec![Block::BulletList(items)];
        if list.title.is_empty() {
            Ok(blocks)
        } else {
            Ok(titled_list(self.inlines(&list.title)?, blocks))
        }
    }

    fn ordered_list(
        &mut self,
        list: &acdc_parser::OrderedList,
        depth: usize,
    ) -> Result<Vec<Block>, FormatError> {
        let mut items = Vec::new();
        for item in &list.items {
            let mut blocks = Vec::new();
            let principal = self.inlines(&item.principal)?;
            if !principal.is_empty() {
                blocks.push(Block::Para(principal));
            }
            blocks.extend(self.blocks(&item.blocks, depth + 1)?);
            items.push(blocks);
        }
        let blocks = vec![Block::OrderedList(
            ListAttributes {
                start: list
                    .metadata
                    .attributes
                    .get_string("start")
                    .and_then(|start| start.parse().ok())
                    .unwrap_or(1),
                style: numbering_style(list.metadata.style.as_deref()),
                delimiter: ListNumberDelimiter::DefaultDelim,
            },
            items,
        )];
        if list.title.is_empty() {
            Ok(blocks)
        } else {
            Ok(titled_list(self.inlines(&list.title)?, blocks))
        }
    }

    fn description_list(
        &mut self,
        list: &acdc_parser::DescriptionList,
        depth: usize,
    ) -> Result<Vec<Block>, FormatError> {
        let mut items = Vec::new();
        for item in &list.items {
            let term = self.inlines(&item.term)?;
            let mut description = Vec::new();
            let principal = self.inlines(&item.principal_text)?;
            if !principal.is_empty() {
                description.push(Block::Para(principal));
            }
            description.extend(self.blocks(&item.description, depth + 1)?);
            items.push((term, vec![description]));
        }
        let blocks = vec![Block::DefinitionList(items)];
        if list.title.is_empty() {
            Ok(blocks)
        } else {
            Ok(titled_list(self.inlines(&list.title)?, blocks))
        }
    }

    fn table(&mut self, table: &acdc_parser::Table, depth: usize) -> Result<Table, FormatError> {
        let mut columns = Vec::new();
        let mut rows = Vec::new();
        if let Some(header) = &table.header {
            rows.push(self.table_row(header, depth)?);
        }
        for row in &table.rows {
            rows.push(self.table_row(row, depth)?);
        }
        let head_rows = if table.header.is_some() {
            vec![rows.remove(0)]
        } else {
            Vec::new()
        };
        let width = rows.first().map_or_else(
            || head_rows.first().map_or(0, |r| r.cells.len()),
            |r| r.cells.len(),
        );
        if width == 0 {
            return Err(unsupported("empty tables"));
        }
        columns.resize(
            width,
            ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            },
        );
        Ok(Table {
            attr: Attr::empty(),
            caption: Caption {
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
                body_rows: rows,
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        })
    }

    fn table_row(&mut self, row: &acdc_parser::TableRow, depth: usize) -> Result<Row, FormatError> {
        let mut cells = Vec::new();
        for column in &row.columns {
            let blocks = self.blocks(&column.content, depth + 1)?;
            let blocks = blocks
                .into_iter()
                .map(|block| match block {
                    Block::Para(inlines) => Block::Plain(inlines),
                    block => block,
                })
                .collect();
            cells.push(Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: i64::try_from(column.rowspan)
                    .map_err(|_| unsupported("table row span"))?,
                column_span: i64::try_from(column.colspan)
                    .map_err(|_| unsupported("table column span"))?,
                blocks,
            });
        }
        Ok(Row {
            attr: Attr::empty(),
            cells,
        })
    }

    fn inlines(&mut self, source: &[acdc_parser::InlineNode]) -> Result<Vec<Inline>, FormatError> {
        let mut merged: Vec<Inline> = Vec::new();
        for inline in self.separate_inlines(source)? {
            match (merged.last_mut(), inline) {
                (Some(Inline::Str(first)), Inline::Str(second)) => first.push_str(&second),
                (_, inline) => merged.push(inline),
            }
        }
        Ok(merged)
    }

    fn separate_inlines(
        &mut self,
        source: &[acdc_parser::InlineNode],
    ) -> Result<Vec<Inline>, FormatError> {
        use acdc_parser::{InlineMacro as M, InlineNode as N};
        let mut result = Vec::new();
        for node in source {
            match node {
                N::PlainText(text) => result.extend(text_inlines(&restore_marker(&text.content))),
                N::RawText(text) if !text.content.contains('<') => {
                    result.extend(text_inlines(&restore_marker(&text.content)));
                }
                N::RawText(text) => result.push(Inline::RawInline(
                    "asciidoc".to_owned(),
                    restore_marker(&text.content),
                )),
                N::VerbatimText(text) => result.push(Inline::Str(restore_marker(&text.content))),
                N::BoldText(text) => result.push(Inline::Strong(self.inlines(&text.content)?)),
                N::ItalicText(text) => result.push(Inline::Emph(self.inlines(&text.content)?)),
                // Pandoc marks up each word of monospaced text by itself.
                N::MonospaceText(text) => {
                    let attr = Attr {
                        identifier: text.id.clone().unwrap_or_default(),
                        classes: text.role.iter().cloned().collect(),
                        key_values: Vec::new(),
                    };
                    let code = inlines_text(&text.content);
                    for (index, word) in code.split_whitespace().enumerate() {
                        if index > 0 {
                            result.push(Inline::Space);
                        }
                        result.push(Inline::Code(attr.clone(), word.to_owned()));
                    }
                }
                N::HighlightText(text) => result.push(Inline::Span(
                    Attr {
                        identifier: text.id.clone().unwrap_or_default(),
                        classes: match &text.role {
                            Some(role) => role
                                .split(['.', ' '])
                                .filter(|class| !class.is_empty())
                                .map(str::to_owned)
                                .collect(),
                            None if text.id.is_some() => Vec::new(),
                            None => vec!["mark".to_owned()],
                        },
                        key_values: Vec::new(),
                    },
                    self.inlines(&text.content)?,
                )),
                N::SubscriptText(text) => {
                    result.push(Inline::Subscript(self.inlines(&text.content)?))
                }
                N::SuperscriptText(text) => {
                    result.push(Inline::Superscript(self.inlines(&text.content)?))
                }
                N::CurvedQuotationText(text) => result.push(Inline::Quoted(
                    folio_core::model::QuoteType::DoubleQuote,
                    self.inlines(&text.content)?,
                )),
                N::CurvedApostropheText(_) | N::StandaloneCurvedApostrophe(_) => {
                    result.push(Inline::Str("’".to_owned()))
                }
                N::LineBreak(_) => result.push(Inline::LineBreak),
                N::InlineAnchor(anchor) => result.push(Inline::Span(
                    Attr {
                        identifier: anchor.id.clone(),
                        ..Attr::empty()
                    },
                    Vec::new(),
                )),
                N::CalloutRef(reference) => {
                    result.push(Inline::Str(format!("<{}>", reference.number)))
                }
                N::Macro(macro_node) => match macro_node {
                    M::Link(link) => {
                        let text = link
                            .text
                            .as_deref()
                            .map(text_inlines)
                            .unwrap_or_else(|| vec![Inline::Str(link.target.to_string())]);
                        result.push(Inline::Link(
                            Attr::empty(),
                            text,
                            Target {
                                url: link.target.to_string(),
                                title: String::new(),
                            },
                        ));
                    }
                    M::Url(url) => {
                        let label = self.inlines(&url.text)?;
                        let label = if label.is_empty() {
                            vec![Inline::Str(url.target.to_string())]
                        } else {
                            label
                        };
                        result.push(Inline::Link(
                            Attr::empty(),
                            label,
                            Target {
                                url: url.target.to_string(),
                                title: String::new(),
                            },
                        ));
                    }
                    M::Mailto(mail) => {
                        let label = self.inlines(&mail.text)?;
                        let label = if label.is_empty() {
                            vec![Inline::Str(mail.target.to_string())]
                        } else {
                            label
                        };
                        result.push(Inline::Link(
                            Attr::empty(),
                            label,
                            Target {
                                url: format!("mailto:{}", mail.target),
                                title: String::new(),
                            },
                        ));
                    }
                    M::Autolink(link) => result.push(Inline::Link(
                        Attr::empty(),
                        vec![Inline::Str(link.url.to_string())],
                        Target {
                            url: link.url.to_string(),
                            title: String::new(),
                        },
                    )),
                    M::CrossReference(reference) => result.push(Inline::Link(
                        Attr {
                            classes: vec!["cross-reference".to_owned()],
                            ..Attr::empty()
                        },
                        self.inlines(&reference.text)?,
                        Target {
                            url: format!("#{}", reference.target),
                            title: String::new(),
                        },
                    )),
                    M::Image(image) => result.push(self.image(image)?),
                    M::Stem(stem) => {
                        result.push(Inline::Math(MathType::InlineMath, stem.content.clone()))
                    }
                    M::Footnote(note) => result.push(Inline::Note(vec![Block::Para(
                        self.inlines(&note.content)?,
                    )])),
                    M::Pass(pass) => result.push(Inline::RawInline(
                        "asciidoc".to_owned(),
                        pass.text.clone().unwrap_or_default(),
                    )),
                    _ => return Err(unsupported("inline macro")),
                },
                _ => return Err(unsupported("inline node")),
            }
        }
        Ok(result)
    }

    /// The line that names the source of a quotation.
    fn attribution(
        &mut self,
        metadata: &acdc_parser::BlockMetadata,
    ) -> Result<Option<Block>, FormatError> {
        let author = match &metadata.attribution {
            Some(author) => self.inlines(author)?,
            None => Vec::new(),
        };
        let title = match &metadata.citetitle {
            Some(title) => self.inlines(title)?,
            None => Vec::new(),
        };
        if author.is_empty() && title.is_empty() {
            return Ok(None);
        }
        let mut line = vec![Inline::Str("—".into()), Inline::Space];
        line.extend(author);
        if !title.is_empty() {
            match line.last_mut() {
                Some(Inline::Str(text)) if text != "—" => text.push(','),
                _ => line.push(Inline::Str(",".into())),
            }
            line.push(Inline::Space);
            line.extend(title);
        }
        Ok(Some(Block::Para(line)))
    }

    /// Asciidoctor's section identifiers: words joined by underscores.
    fn section_identifier(&mut self, title: &[Inline]) -> String {
        let text = crate::layout::blocks::stringify(title).to_lowercase();
        let words: Vec<&str> = text
            .split(|ch: char| ch.is_whitespace() || matches!(ch, '-' | '.' | '_'))
            .filter(|word| !word.is_empty())
            .collect();
        let base = format!("_{}", words.join("_"));
        let mut identifier = base.clone();
        let mut number = 1_usize;
        while !self.used_identifiers.insert(identifier.clone()) {
            number += 1;
            identifier = format!("{base}_{number}");
        }
        identifier
    }

    /// A block image; its attributes go on a wrapper Pandoc puts around it.
    fn figure(&mut self, image: &acdc_parser::Image) -> Result<Block, FormatError> {
        let caption = self.inlines(&image.title)?;
        let Inline::Image(attr, _, target) = self.image(image)? else {
            return Err(unsupported("image block"));
        };
        let mut key_values = attr.key_values;
        let alt = key_values
            .iter()
            .position(|(key, _)| key == "alt")
            .map(|index| key_values.remove(index).1)
            .unwrap_or_default();
        key_values.sort();
        let long = if caption.is_empty() {
            Vec::new()
        } else {
            vec![Block::Plain(caption)]
        };
        let picture = Inline::Image(Attr::empty(), text_inlines(&alt), target);
        let figure = Block::Figure(
            Attr::empty(),
            Caption { short: None, long },
            vec![Block::Plain(vec![picture])],
        );
        if attr.identifier.is_empty() && attr.classes.is_empty() && key_values.is_empty() {
            return Ok(figure);
        }
        key_values.insert(0, ("wrapper".to_owned(), "1".to_owned()));
        let wrapper = Attr { key_values, ..attr };
        Ok(Block::Div(wrapper, vec![figure]))
    }

    fn image(&mut self, image: &acdc_parser::Image) -> Result<Inline, FormatError> {
        let uri = image.source.to_string();
        let target = match self.context.resolve(&uri) {
            Err(error) if error.code.is_limit() => {
                return Err(FormatError::new(
                    "asciidoc",
                    format!("image resource could not be resolved: {error}"),
                ));
            }
            Ok(ResolvedResource::Remote(_)) | Err(_) => Target {
                url: uri,
                title: String::new(),
            },
            Ok(ResolvedResource::Embedded { asset, fragment }) => {
                let logical_path = asset.logical_paths.first().cloned().ok_or_else(|| {
                    FormatError::new("asciidoc", "resolved image has no logical media path")
                })?;
                self.media
                    .insert(asset.clone())
                    .map_err(|error| FormatError::new("asciidoc", error.to_string()))?;
                self.media_references.push(MediaReference {
                    logical_path: logical_path.clone(),
                    digest: asset.digest,
                });
                Target {
                    url: fragment.map_or(logical_path.clone(), |fragment| {
                        format!("{logical_path}#{fragment}")
                    }),
                    title: String::new(),
                }
            }
        };
        Ok(Inline::Image(
            attributes(&image.metadata),
            self.inlines(&image.title)?,
            target,
        ))
    }
}

fn map_metadata(
    parsed: &acdc_parser::Document,
    source: &str,
) -> Result<BTreeMap<String, MetaValue>, FormatError> {
    let mut metadata = BTreeMap::new();
    if let Some(header) = &parsed.header {
        if !header.title.is_empty() {
            metadata.insert(
                "title".to_owned(),
                MetaValue::Inlines(plain_inlines(&header.title)?),
            );
        }
        if !header.authors.is_empty() {
            let authors = header
                .authors
                .iter()
                .map(|author| {
                    let mut inlines =
                        text_inlines(&format!("{} {}", author.first_name, author.last_name));
                    if let Some(email) = &author.email {
                        inlines.extend([
                            Inline::Space,
                            Inline::Str("(".to_owned()),
                            Inline::Link(
                                Attr::empty(),
                                vec![Inline::Str(email.clone())],
                                Target {
                                    url: format!("mailto:{email}"),
                                    title: String::new(),
                                },
                            ),
                            Inline::Str(")".to_owned()),
                        ]);
                    }
                    MetaValue::Inlines(inlines)
                })
                .collect();
            metadata.insert("author".to_owned(), MetaValue::List(authors));
        }
    }
    let declared = declared_attribute_names(source);
    for (name, value) in parsed.attributes.iter() {
        if declared.contains(name)
            && !matches!(
                name.as_str(),
                "author" | "authors" | "title" | "doctype" | "backend"
            )
        {
            let value = match value {
                acdc_parser::AttributeValue::String(value) => MetaValue::String(value.clone()),
                acdc_parser::AttributeValue::Bool(value) => MetaValue::Bool(*value),
                acdc_parser::AttributeValue::None => MetaValue::Bool(false),
                _ => return Err(unsupported("document attribute value")),
            };
            metadata.insert(name.clone(), value);
        }
    }
    Ok(metadata)
}

fn declared_attribute_names(source: &str) -> HashSet<String> {
    source
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix(':')?;
            let (name, _) = rest.split_once(':')?;
            (!name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .then(|| name.to_owned())
        })
        .collect()
}

fn plain_inlines(source: &acdc_parser::Title) -> Result<Vec<Inline>, FormatError> {
    // Titles may contain inline markup, so use the same semantics as ordinary text nodes.
    let mut result = Vec::new();
    for node in source.iter() {
        match node {
            acdc_parser::InlineNode::PlainText(text) => result.extend(text_inlines(&text.content)),
            acdc_parser::InlineNode::BoldText(text) => result.push(Inline::Strong(text_inlines(
                &acdc_parser::inlines_to_string(&text.content),
            ))),
            acdc_parser::InlineNode::ItalicText(text) => result.push(Inline::Emph(text_inlines(
                &acdc_parser::inlines_to_string(&text.content),
            ))),
            _ => return Err(unsupported("metadata title markup")),
        }
    }
    Ok(result)
}

fn numbering_style(style: Option<&str>) -> ListNumberStyle {
    match style {
        Some("arabic") => ListNumberStyle::Decimal,
        Some("loweralpha") => ListNumberStyle::LowerAlpha,
        Some("upperalpha") => ListNumberStyle::UpperAlpha,
        Some("lowerroman") => ListNumberStyle::LowerRoman,
        Some("upperroman") => ListNumberStyle::UpperRoman,
        _ => ListNumberStyle::DefaultStyle,
    }
}

/// Column alignments and widths from a `cols` attribute.
fn column_specs(source: &str) -> Vec<ColumnSpec> {
    let mut alignments = Vec::new();
    let mut weights: Vec<Option<f64>> = Vec::new();
    for column in source.split([',', ';']) {
        let column = column.trim();
        let (count, column) = match column.split_once('*') {
            Some((count, rest)) => (count.trim().parse().unwrap_or(1_usize).min(1000), rest),
            None => (1, column),
        };
        let alignment = match column.chars().next() {
            Some('<') => Alignment::Left,
            Some('>') => Alignment::Right,
            Some('^') => Alignment::Center,
            _ => Alignment::Default,
        };
        let digits: String = column
            .chars()
            .skip_while(|ch| !ch.is_ascii_digit())
            .take_while(char::is_ascii_digit)
            .collect();
        for _ in 0..count {
            alignments.push(alignment);
            weights.push(digits.parse().ok());
        }
    }
    let total: f64 = weights.iter().map(|weight| weight.unwrap_or(1.0)).sum();
    let weighted = weights.iter().any(Option::is_some) && total > 0.0;
    alignments
        .into_iter()
        .zip(weights)
        .map(|(alignment, weight)| ColumnSpec {
            alignment,
            width: weighted.then(|| weight.unwrap_or(1.0) / total),
        })
        .collect()
}

fn attributes(metadata: &acdc_parser::BlockMetadata) -> Attr {
    let mut attr = Attr {
        identifier: metadata
            .id
            .as_ref()
            .map_or_else(String::new, |anchor| anchor.id.clone()),
        classes: metadata.roles.clone(),
        key_values: Vec::new(),
    };
    for (key, value) in metadata.attributes.iter() {
        let value = match value {
            acdc_parser::AttributeValue::String(value) => value.clone(),
            acdc_parser::AttributeValue::Bool(value) => value.to_string(),
            acdc_parser::AttributeValue::None => String::new(),
            _ => value.to_string(),
        };
        attr.key_values.push((key.clone(), value));
    }
    attr
}

fn text_inlines(text: &str) -> Vec<Inline> {
    let mut inlines = Vec::new();
    let mut buffer = String::new();
    let mut whitespace: Option<char> = None;
    for character in text.chars() {
        if character.is_whitespace() {
            if !buffer.is_empty() {
                inlines.push(Inline::Str(std::mem::take(&mut buffer)));
            }
            let current = if character == '\n' || character == '\r' {
                '\n'
            } else {
                ' '
            };
            if whitespace != Some(current) {
                inlines.push(if current == '\n' {
                    Inline::SoftBreak
                } else {
                    Inline::Space
                });
                whitespace = Some(current);
            }
        } else {
            buffer.push(character);
            whitespace = None;
        }
    }
    if !buffer.is_empty() {
        inlines.push(Inline::Str(buffer));
    }
    inlines
}

fn inlines_text(inlines: &[acdc_parser::InlineNode]) -> String {
    acdc_parser::inlines_to_string(inlines)
}

fn verbatim(inlines: &[acdc_parser::InlineNode]) -> Result<String, FormatError> {
    let mut output = String::new();
    for inline in inlines {
        match inline {
            acdc_parser::InlineNode::VerbatimText(text) => {
                output.push_str(&restore_marker(&text.content))
            }
            acdc_parser::InlineNode::PlainText(text) => {
                output.push_str(&restore_marker(&text.content))
            }
            _ => return Err(unsupported("styled text in a verbatim block")),
        }
    }
    Ok(output)
}

fn unsupported(feature: &str) -> FormatError {
    FormatError::new(
        "asciidoc",
        format!("unsupported or unsafe AsciiDoc syntax: {feature}"),
    )
}

fn protect_escaped_attribute_refs(source: &str) -> Result<String, FormatError> {
    let mut output = String::with_capacity(source.len());
    let lines = source.split_inclusive('\n');
    let mut in_delimited = false;
    for line in lines {
        let trimmed = line.trim();
        if is_delimiter(trimmed) {
            in_delimited = !in_delimited;
            output.push_str(line);
            continue;
        }
        if in_delimited {
            output.push_str(line);
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut index = 0;
        while index < chars.len() {
            if chars[index] == '\\' && chars.get(index + 1) == Some(&'{') {
                let mut end = index + 2;
                while end < chars.len() && chars[end] != '}' {
                    end += 1;
                }
                if end < chars.len() {
                    output.push(ESCAPED_ATTRIBUTE_OPEN);
                    output.extend(chars[index + 2..end].iter());
                    output.push(ESCAPED_ATTRIBUTE_CLOSE);
                    index = end + 1;
                    continue;
                }
            }
            output.push(chars[index]);
            index += 1;
        }
    }
    if output.len() > MAX_EXPANDED_BYTES {
        return Err(unsupported("escaped attribute expansion limit"));
    }
    Ok(output)
}

fn restore_marker(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character == ESCAPED_ATTRIBUTE_OPEN {
            let mut name = String::new();
            for next in chars.by_ref() {
                if next == ESCAPED_ATTRIBUTE_CLOSE {
                    break;
                }
                name.push(next);
            }
            result.push('{');
            result.push_str(&name);
            result.push('}');
        } else {
            result.push(character);
        }
    }
    result
}

fn restore_escaped_attributes(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Para(inlines) | Block::Plain(inlines) => restore_inlines(inlines),
            Block::Header(_, _, inlines) => restore_inlines(inlines),
            Block::CodeBlock(_, code) | Block::RawBlock(_, code) => *code = restore_marker(code),
            Block::BlockQuote(blocks) | Block::Div(_, blocks) => restore_escaped_attributes(blocks),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    restore_escaped_attributes(item);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    restore_inlines(term);
                    for definition in definitions {
                        restore_escaped_attributes(definition);
                    }
                }
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    restore_inlines(line);
                }
            }
            Block::Figure(_, _, blocks) => restore_escaped_attributes(blocks),
            Block::Table(table) => {
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(
                        table
                            .bodies
                            .iter_mut()
                            .flat_map(|body| body.body_rows.iter_mut()),
                    )
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        restore_escaped_attributes(&mut cell.blocks);
                    }
                }
            }
            Block::HorizontalRule => {}
        }
    }
}

fn restore_inlines(inlines: &mut [Inline]) {
    for inline in inlines {
        match inline {
            Inline::Str(text)
            | Inline::Code(_, text)
            | Inline::Math(_, text)
            | Inline::RawInline(_, text) => *text = restore_marker(text),
            Inline::Emph(inner)
            | Inline::Underline(inner)
            | Inline::Strong(inner)
            | Inline::Strikeout(inner)
            | Inline::Superscript(inner)
            | Inline::Subscript(inner)
            | Inline::SmallCaps(inner)
            | Inline::Quoted(_, inner)
            | Inline::Span(_, inner)
            | Inline::Link(_, inner, _)
            | Inline::Image(_, inner, _) => restore_inlines(inner),
            Inline::Cite(_, inner) => restore_inlines(inner),
            Inline::Note(blocks) => restore_escaped_attributes(blocks),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => {}
        }
    }
}

fn title_block(inlines: Vec<Inline>) -> Block {
    Block::Div(
        Attr {
            classes: vec!["title".to_owned()],
            ..Attr::empty()
        },
        vec![Block::Para(inlines)],
    )
}

fn titled_list(title: Vec<Inline>, blocks: Vec<Block>) -> Vec<Block> {
    let mut content = vec![title_block(title)];
    content.extend(blocks);
    vec![Block::Div(Attr::empty(), content)]
}

fn is_delimiter(line: &str) -> bool {
    matches!(
        line,
        "----" | "...." | "____" | "****" | "++++" | "====" | "|===" | "////"
    )
}

fn reject_unsupported_preprocessor(source: &str) -> Result<(), FormatError> {
    for line in source.lines() {
        let trimmed = line.trim_start();
        if ["ifdef::", "ifndef::", "ifeval::", "endif::"]
            .iter()
            .any(|directive| trimmed.starts_with(directive))
        {
            return Err(unsupported("conditional preprocessing directives"));
        }
    }
    Ok(())
}

struct IncludeExpansion {
    text: String,
    paths: Vec<String>,
}

fn expand_includes(
    source: &str,
    tab_stop: usize,
    context: &mut ConversionContext,
) -> Result<IncludeExpansion, FormatError> {
    let mut expander = IncludeExpander {
        context,
        tab_stop,
        stack: Vec::new(),
        total: source.len(),
        started: Instant::now(),
        paths: Vec::new(),
    };
    if let Some(path) = expander.context.source_path() {
        expander.stack.push(path);
    }
    let base = expander.context.input_base().to_owned();
    let text = expander.expand(source, &base, 0)?;
    Ok(IncludeExpansion {
        text,
        paths: expander.paths,
    })
}

struct IncludeExpander<'a> {
    context: &'a mut ConversionContext,
    tab_stop: usize,
    stack: Vec<PathBuf>,
    total: usize,
    started: Instant,
    paths: Vec<String>,
}

impl IncludeExpander<'_> {
    fn expand(&mut self, source: &str, base: &Path, depth: usize) -> Result<String, FormatError> {
        if depth > MAX_INCLUDE_DEPTH {
            return Err(unsupported("include nesting limit"));
        }
        if self.started.elapsed() > Duration::from_secs(30) {
            return Err(unsupported("include time limit"));
        }
        let mut output = String::with_capacity(source.len());
        let mut in_delimited = false;
        let mut conditional = false;
        for line in source.split_inclusive('\n') {
            let trimmed = line.trim();
            if is_delimiter(trimmed) {
                in_delimited = !in_delimited;
                output.push_str(line);
                continue;
            }
            if trimmed.starts_with("ifdef::") || trimmed.starts_with("ifndef::") {
                conditional = true;
                output.push_str(line);
                continue;
            }
            if trimmed.starts_with("endif::") {
                conditional = false;
                output.push_str(line);
                continue;
            }
            if !in_delimited && trimmed.starts_with("include::") {
                if conditional {
                    return Err(unsupported("include directives inside conditional regions"));
                }
                let directive = trimmed.strip_prefix("include::").unwrap_or_default();
                let (target, options) = directive
                    .split_once('[')
                    .ok_or_else(|| unsupported("malformed include directive"))?;
                if !options.starts_with("]") || options != "]" {
                    return Err(unsupported("include options"));
                }
                let target = target.trim();
                if target.is_empty() || target.contains(['[', ']']) {
                    return Err(unsupported("include target"));
                }
                let (path, bytes) = self
                    .context
                    .read_source_file(base, Path::new(target))
                    .map_err(|error| FormatError::new("asciidoc", error.to_string()))?;
                if self.stack.contains(&path) {
                    return Err(unsupported("cyclic include"));
                }
                let text = std::str::from_utf8(&bytes).map_err(|error| {
                    FormatError::new("asciidoc", format!("included source is not UTF-8: {error}"))
                })?;
                self.total = self
                    .total
                    .checked_add(text.len())
                    .ok_or_else(|| unsupported("expanded source size"))?;
                if self.total > MAX_EXPANDED_BYTES {
                    return Err(unsupported("expanded source byte limit"));
                }
                if text.contains(ESCAPED_ATTRIBUTE_OPEN) || text.contains(ESCAPED_ATTRIBUTE_CLOSE) {
                    return Err(unsupported(
                        "included source contains reserved internal marker characters",
                    ));
                }
                let text = normalize_tabs_bounded(text, self.tab_stop, true, MAX_EXPANDED_BYTES)?;
                let text = protect_escaped_attribute_refs(text.as_ref())?;
                let marker_index = self.paths.len();
                self.paths.push(path.display().to_string());
                self.stack.push(path.clone());
                let expanded = self.expand(&text, path.parent().unwrap_or(base), depth + 1)?;
                self.stack.pop();
                output.push_str(&format!("\n[.folioforgeincluded{marker_index}]\n====\n"));
                output.push_str(&expanded);
                if !expanded.ends_with('\n') {
                    output.push('\n');
                }
                output.push_str("====\n\n");
            } else {
                output.push_str(line);
            }
        }
        Ok(output)
    }
}
