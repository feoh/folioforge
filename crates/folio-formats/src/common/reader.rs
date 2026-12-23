//! CommonMark, `commonmark_x` and GFM input: profile extensions, block-tree
//! conversion to the document model, metadata blocks and heading identifiers.
use super::Profile;
use super::attributes::{append_attributes, parse_attributes, parse_raw_attribute};
use super::blocks::{
    AlertKind, BlockTree, CodeFence, Kind, ListKind, MAX_BLOCK_DEPTH, parse_blocks,
};
use super::inlines::{InlineContext, MAX_INLINE_DEPTH, parse_inlines};
use super::scan::{LinkRefDefinition, normalize_label, unescape};
use super::yaml::{self, Yaml};
use crate::markdown::MarkdownOptions;
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, ListAttributes, MathType,
    MetaValue, Row, Table, TableBody, TableFoot, TableHead,
};
use folio_core::resource::ConversionContext;
use std::collections::{BTreeMap, HashMap};

/// Every extension name Pandoc 3.14 lists for the CommonMark-family readers.
const PROFILE_EXTENSIONS: &[&str] = &[
    "alerts",
    "ascii_identifiers",
    "attributes",
    "autolink_bare_uris",
    "bracketed_spans",
    "definition_lists",
    "east_asian_line_breaks",
    "emoji",
    "fancy_lists",
    "fenced_divs",
    "footnotes",
    "gfm_auto_identifiers",
    "hard_line_breaks",
    "implicit_figures",
    "implicit_header_references",
    "pipe_tables",
    "raw_attribute",
    "raw_html",
    "rebase_relative_paths",
    "smart",
    "sourcepos",
    "strikeout",
    "subscript",
    "superscript",
    "task_lists",
    "tex_math_dollars",
    "tex_math_gfm",
    "wikilinks_title_after_pipe",
    "wikilinks_title_before_pipe",
    "yaml_metadata_block",
];

/// Extensions this reader implements; others may be disabled but not enabled.
/// `raw_html` is accepted but, as in Pandoc 3.14, raw HTML is always parsed.
const IMPLEMENTED_EXTENSIONS: &[&str] = &[
    "alerts",
    "ascii_identifiers",
    "attributes",
    "autolink_bare_uris",
    "bracketed_spans",
    "definition_lists",
    "east_asian_line_breaks",
    "emoji",
    "fancy_lists",
    "fenced_divs",
    "footnotes",
    "gfm_auto_identifiers",
    "hard_line_breaks",
    "implicit_figures",
    "implicit_header_references",
    "pipe_tables",
    "raw_attribute",
    "raw_html",
    "rebase_relative_paths",
    "smart",
    "strikeout",
    "subscript",
    "superscript",
    "task_lists",
    "tex_math_dollars",
    "tex_math_gfm",
    "wikilinks_title_after_pipe",
    "wikilinks_title_before_pipe",
    "yaml_metadata_block",
];

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Extensions {
    pub preserve_tabs: bool,
    pub tab_stop: Option<usize>,
    pub alerts: bool,
    pub ascii_identifiers: bool,
    pub attributes: bool,
    pub autolink_bare_uris: bool,
    pub bracketed_spans: bool,
    pub definition_lists: bool,
    pub east_asian_line_breaks: bool,
    pub emoji: bool,
    pub fancy_lists: bool,
    pub fenced_divs: bool,
    pub footnotes: bool,
    pub gfm_auto_identifiers: bool,
    pub hard_line_breaks: bool,
    pub implicit_figures: bool,
    pub implicit_header_references: bool,
    pub pipe_tables: bool,
    pub raw_attribute: bool,
    pub rebase_relative_paths: bool,
    pub smart: bool,
    pub strikeout: bool,
    pub subscript: bool,
    pub superscript: bool,
    pub task_lists: bool,
    pub tex_math_dollars: bool,
    pub tex_math_gfm: bool,
    pub wikilinks_title_after_pipe: bool,
    pub wikilinks_title_before_pipe: bool,
    pub yaml_metadata_block: bool,
}

impl Extensions {
    fn set(&mut self, name: &str, enabled: bool) {
        let flag = match name {
            "alerts" => &mut self.alerts,
            "ascii_identifiers" => &mut self.ascii_identifiers,
            "attributes" => &mut self.attributes,
            "bracketed_spans" => &mut self.bracketed_spans,
            "definition_lists" => &mut self.definition_lists,
            "east_asian_line_breaks" => &mut self.east_asian_line_breaks,
            "fenced_divs" => &mut self.fenced_divs,
            "fancy_lists" => &mut self.fancy_lists,
            "raw_attribute" => &mut self.raw_attribute,
            "autolink_bare_uris" => &mut self.autolink_bare_uris,
            "emoji" => &mut self.emoji,
            "footnotes" => &mut self.footnotes,
            "gfm_auto_identifiers" => &mut self.gfm_auto_identifiers,
            "hard_line_breaks" => &mut self.hard_line_breaks,
            "implicit_figures" => &mut self.implicit_figures,
            "implicit_header_references" => &mut self.implicit_header_references,
            "pipe_tables" => &mut self.pipe_tables,
            "rebase_relative_paths" => &mut self.rebase_relative_paths,
            "smart" => &mut self.smart,
            "strikeout" => &mut self.strikeout,
            "subscript" => &mut self.subscript,
            "superscript" => &mut self.superscript,
            "task_lists" => &mut self.task_lists,
            "tex_math_dollars" => &mut self.tex_math_dollars,
            "tex_math_gfm" => &mut self.tex_math_gfm,
            "wikilinks_title_after_pipe" => &mut self.wikilinks_title_after_pipe,
            "wikilinks_title_before_pipe" => &mut self.wikilinks_title_before_pipe,
            "yaml_metadata_block" => &mut self.yaml_metadata_block,
            _ => return,
        };
        *flag = enabled;
    }
}

fn profile_name(profile: Profile) -> &'static str {
    match profile {
        Profile::CommonMark => "commonmark",
        Profile::CommonMarkX => "commonmark_x",
        Profile::Gfm => "gfm",
    }
}

/// Reads CommonMark-family input with the pinned Pandoc 3.14 extension defaults.
pub struct CommonMarkReader(pub Profile);

impl CommonMarkReader {
    fn extensions(&self, options: &FormatOptions) -> Result<Extensions, FormatError> {
        let name = profile_name(self.0);
        let defaults = MarkdownOptions::for_format(name)
            .map_err(|error| FormatError::new(name, error.to_string()))?;
        let mut extensions = Extensions {
            preserve_tabs: options.preserve_tabs,
            tab_stop: options.tab_stop,
            ..Extensions::default()
        };
        for extension in IMPLEMENTED_EXTENSIONS {
            extensions.set(extension, defaults.extension_enabled(extension));
        }
        for override_ in &options.extensions {
            if !PROFILE_EXTENSIONS.contains(&override_.name.as_str()) {
                return Err(FormatError::new(
                    name,
                    format!("unknown extension {:?}", override_.name),
                ));
            }
            if override_.enabled && !IMPLEMENTED_EXTENSIONS.contains(&override_.name.as_str()) {
                return Err(FormatError::new(
                    name,
                    format!(
                        "extension {:?} is not implemented by the CommonMark reader",
                        override_.name
                    ),
                ));
            }
            extensions.set(&override_.name, override_.enabled);
        }
        Ok(extensions)
    }
}

impl Reader for CommonMarkReader {
    fn supports_extension(&self, name: &str) -> bool {
        PROFILE_EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let name = profile_name(self.0);
        if options.tab_stop == Some(0) {
            return Err(FormatError::new(name, "tab stop must be greater than zero"));
        }
        let source = std::str::from_utf8(source).map_err(|error| {
            FormatError::new(name, format!("input is not valid UTF-8: {error}"))
        })?;
        let source = normalize_source(
            source.strip_prefix('\u{feff}').unwrap_or(source),
            options.preserve_tabs,
            options.tab_stop.unwrap_or(TAB_STOP),
        )
        .map_err(|message| FormatError::new(name, message))?;
        let extensions = self.extensions(options)?;
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        let mut body = source.as_str();
        if extensions.yaml_metadata_block
            && let Some((yaml_text, rest)) = metadata_block(&source)
        {
            let parsed = yaml::parse_document(yaml_text).map_err(|error| {
                FormatError::new(name, format!("Error parsing YAML metadata: {error}"))
            })?;
            // A block whose YAML is not a mapping is ordinary CommonMark text.
            match parsed {
                Yaml::Mapping(entries) => {
                    for (key, value) in entries {
                        let value = meta_value(value, &extensions)
                            .map_err(|error| FormatError::new(name, error))?;
                        document.metadata.insert(key, value);
                    }
                    body = rest;
                }
                Yaml::Null => body = rest,
                _ => {}
            }
        }
        let link_base = if extensions.rebase_relative_paths {
            // Use the input spelling, not the canonicalized resource root.
            // Pandoc retains relative directories and does not resolve `..`.
            context
                .source()
                .and_then(|source| source.rsplit_once('/'))
                .map(|(directory, _)| directory)
                .filter(|directory| *directory != ".")
        } else {
            None
        };
        document.blocks = parse_normalized_document_blocks(body, &extensions, link_base)
            .map_err(|error| FormatError::new(name, error))?;
        crate::md::media::resolve_embedded_images(&mut document, context, name)?;
        if extensions.east_asian_line_breaks {
            super::east_asian::remove_soft_breaks(&mut document);
        }
        Ok(document)
    }
}

/// Pandoc's `yamlMetaBlock`: `---`, a non-blank line, and a `---`/`...` closing line.
fn metadata_block(source: &str) -> Option<(&str, &str)> {
    let first_end = source.find('\n')?;
    if source[..first_end].trim_end() != "---" {
        return None;
    }
    let body_start = first_end + 1;
    let first_body_line = source[body_start..].split('\n').next()?;
    if first_body_line.trim().is_empty() {
        return None;
    }
    let mut offset = body_start;
    while offset < source.len() {
        let line_end = source[offset..]
            .find('\n')
            .map_or(source.len(), |index| offset + index);
        let line = &source[offset..line_end];
        if (line.starts_with("---") || line.starts_with("...")) && line[3..].trim().is_empty() {
            let yaml = &source[body_start..offset];
            let mut rest = (line_end + 1).min(source.len());
            while rest < source.len() {
                let next_end = source[rest..]
                    .find('\n')
                    .map_or(source.len(), |index| rest + index);
                if !source[rest..next_end].trim().is_empty() {
                    break;
                }
                rest = (next_end + 1).min(source.len());
            }
            return Some((yaml, &source[rest..]));
        }
        offset = line_end + 1;
    }
    None
}

fn meta_value(value: Yaml, extensions: &Extensions) -> Result<MetaValue, String> {
    Ok(match value {
        Yaml::Null => MetaValue::String(String::new()),
        Yaml::Bool(value) => MetaValue::Bool(value),
        Yaml::Sequence(items) => MetaValue::List(
            items
                .into_iter()
                .map(|item| meta_value(item, extensions))
                .collect::<Result<_, _>>()?,
        ),
        Yaml::Mapping(entries) => MetaValue::Map(
            entries
                .into_iter()
                .map(|(key, value)| Ok((key, meta_value(value, extensions)?)))
                .collect::<Result<BTreeMap<_, _>, String>>()?,
        ),
        Yaml::Text(text) => {
            let blocks = parse_document_blocks(&text, extensions, None)?;
            if text.trim_end_matches([' ', '\t']).ends_with('\n') {
                MetaValue::Blocks(blocks)
            } else {
                MetaValue::Inlines(blocks_to_inlines(blocks))
            }
        }
    })
}

/// Collapse a metadata scalar's blocks into inline content.
fn blocks_to_inlines(blocks: Vec<Block>) -> Vec<Inline> {
    let mut inlines = Vec::new();
    for block in blocks {
        match block {
            Block::Plain(content) | Block::Para(content) | Block::Header(_, _, content) => {
                inlines.extend(content);
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    inlines.extend(blocks_to_inlines(item));
                }
            }
            Block::BlockQuote(content) | Block::Div(_, content) => {
                inlines.extend(blocks_to_inlines(content));
            }
            Block::CodeBlock(attr, text) => inlines.push(Inline::Code(attr, text)),
            Block::RawBlock(format, text) => inlines.push(Inline::RawInline(format, text)),
            _ => {}
        }
    }
    inlines
}

/// Pandoc's input filters: drop carriage returns, expand tabs to 4-column stops
/// unless preservation is requested, and end every line with a newline.
fn normalize_source(source: &str, preserve_tabs: bool, tab_stop: usize) -> Result<String, String> {
    const MAX_NORMALIZED_SOURCE_BYTES: usize = 128 * 1024 * 1024;
    let mut normalized = String::with_capacity(
        source
            .len()
            .saturating_add(1)
            .min(MAX_NORMALIZED_SOURCE_BYTES),
    );
    for line in source.split_terminator('\n') {
        let mut column = 0;
        for ch in line.chars() {
            match ch {
                '\r' => {}
                '\t' if !preserve_tabs => {
                    let spaces = tab_stop - column % tab_stop;
                    if normalized.len().saturating_add(spaces).saturating_add(1)
                        > MAX_NORMALIZED_SOURCE_BYTES
                    {
                        return Err(
                            "expanded commonmark input exceeds the 128 MiB source limit".into()
                        );
                    }
                    normalized.extend(std::iter::repeat_n(' ', spaces));
                    column += spaces;
                }
                _ => {
                    if normalized.len().saturating_add(ch.len_utf8() + 1)
                        > MAX_NORMALIZED_SOURCE_BYTES
                    {
                        return Err(
                            "normalized commonmark input exceeds the 128 MiB source limit".into(),
                        );
                    }
                    normalized.push(ch);
                    column += 1;
                }
            }
        }
        if normalized.len() == MAX_NORMALIZED_SOURCE_BYTES {
            return Err("normalized commonmark input exceeds the 128 MiB source limit".into());
        }
        normalized.push('\n');
    }
    Ok(normalized)
}

const TAB_STOP: usize = 4;

fn parse_document_blocks(
    source: &str,
    extensions: &Extensions,
    link_base: Option<&str>,
) -> Result<Vec<Block>, String> {
    let source = normalize_source(
        source,
        extensions.preserve_tabs,
        extensions.tab_stop.unwrap_or(TAB_STOP),
    )?;
    parse_normalized_document_blocks(&source, extensions, link_base)
}

fn parse_normalized_document_blocks(
    source: &str,
    extensions: &Extensions,
    link_base: Option<&str>,
) -> Result<Vec<Block>, String> {
    let tree = parse_blocks(source, extensions);
    if tree.depth_exceeded {
        return Err(format!("block nesting limit {MAX_BLOCK_DEPTH} exceeded"));
    }
    let mut blocks = convert_tree(&tree, extensions, &tree.references, link_base)?;
    if !extensions.implicit_header_references {
        return Ok(blocks);
    }
    // Headings act as link reference definitions targeting their identifiers; explicit
    // definitions and earlier headings win. Inline parsing reruns with the additions.
    let mut labels = Vec::new();
    collect_heading_labels(&tree, BlockTree::ROOT, extensions, &mut labels);
    let mut identifiers = Vec::new();
    visit_headers(&mut blocks, &mut |attr, _| {
        identifiers.push(attr.identifier.clone())
    });
    if labels.len() != identifiers.len() {
        return Ok(blocks);
    }
    let mut references = tree.references.clone();
    let mut added = false;
    for (label, identifier) in labels.into_iter().zip(identifiers) {
        let key = normalize_label(&label);
        if identifier.is_empty() || key.is_empty() || references.contains_key(&key) {
            continue;
        }
        references.insert(
            key,
            LinkRefDefinition {
                label,
                url: format!("#{identifier}"),
                title: String::new(),
            },
        );
        added = true;
    }
    if added {
        convert_tree(&tree, extensions, &references, link_base)
    } else {
        Ok(blocks)
    }
}

/// Raw heading texts in document order, matching the headers `visit_headers` sees.
fn collect_heading_labels(
    tree: &BlockTree,
    node: usize,
    extensions: &Extensions,
    labels: &mut Vec<String>,
) {
    for &child in &tree.nodes[node].children {
        match &tree.nodes[child].kind {
            Kind::Heading(_) => {
                let content = &tree.nodes[child].content;
                let label = if extensions.attributes {
                    split_trailing_attributes(content).0
                } else {
                    content
                };
                labels.push(label.to_owned());
            }
            Kind::FootnoteDefinition(_) => {}
            _ => collect_heading_labels(tree, child, extensions, labels),
        }
    }
}

fn convert_tree(
    tree: &BlockTree,
    extensions: &Extensions,
    references: &HashMap<String, LinkRefDefinition>,
    link_base: Option<&str>,
) -> Result<Vec<Block>, String> {
    let no_footnotes = HashMap::new();
    let mut footnotes = HashMap::new();
    let footnote_context = InlineContext {
        ext: extensions,
        references,
        footnotes: &no_footnotes,
        link_base,
        depth_exceeded: std::cell::Cell::new(false),
    };
    let footnote_converter = Converter {
        tree,
        ctx: footnote_context,
        attribute_ids: Default::default(),
    };
    for &child in &tree.nodes[BlockTree::ROOT].children {
        if let Kind::FootnoteDefinition(label) = &tree.nodes[child].kind
            && !footnotes.contains_key(label)
        {
            let blocks = footnote_converter.children(child, false);
            footnotes.insert(label.clone(), blocks);
        }
    }
    let converter = Converter {
        tree,
        ctx: InlineContext {
            ext: extensions,
            references,
            footnotes: &footnotes,
            link_base,
            depth_exceeded: std::cell::Cell::new(false),
        },
        attribute_ids: Default::default(),
    };
    let mut blocks = converter.children(BlockTree::ROOT, false);
    if footnote_converter.ctx.depth_exceeded.get() || converter.ctx.depth_exceeded.get() {
        return Err(format!("inline nesting limit {MAX_INLINE_DEPTH} exceeded"));
    }
    if extensions.gfm_auto_identifiers {
        let mut reserved = footnote_converter.attribute_ids.take();
        reserved.extend(converter.attribute_ids.take());
        assign_identifiers(&mut blocks, reserved, extensions.ascii_identifiers);
    }
    Ok(blocks)
}

struct Converter<'a> {
    tree: &'a BlockTree,
    ctx: InlineContext<'a>,
    /// Identifiers given by attribute lines; automatic heading IDs avoid them.
    attribute_ids: std::cell::RefCell<Vec<String>>,
}

impl Converter<'_> {
    fn inlines(&self, text: &str) -> Vec<Inline> {
        parse_inlines(text, &self.ctx)
    }

    fn children(&self, node: usize, tight: bool) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut pending: Option<Attr> = None;
        for &child in &self.tree.nodes[node].children {
            if let Kind::AttributeBlock(attr) = &self.tree.nodes[child].kind {
                pending = Some(attr.clone());
                continue;
            }
            let Some(block) = self.block(child, tight) else {
                // A footnote definition swallows a preceding attribute line.
                if matches!(self.tree.nodes[child].kind, Kind::FootnoteDefinition(_)) {
                    pending = None;
                }
                continue;
            };
            blocks.push(match pending.take() {
                // The term paragraph absorbed the attribute line when the list formed.
                Some(_) if matches!(self.tree.nodes[child].kind, Kind::DefinitionList) => block,
                Some(attr) => {
                    if !attr.identifier.is_empty() {
                        self.attribute_ids
                            .borrow_mut()
                            .push(attr.identifier.clone());
                    }
                    attach_block_attributes(&self.tree.nodes[child].kind, block, attr)
                }
                None => block,
            });
        }
        blocks
    }

    fn block(&self, index: usize, tight: bool) -> Option<Block> {
        let node = &self.tree.nodes[index];
        Some(match &node.kind {
            Kind::Document
            | Kind::Item(..)
            | Kind::FootnoteDefinition(_)
            | Kind::AttributeBlock(_)
            | Kind::DefinitionTerm
            | Kind::Definition(..) => return None,
            Kind::Paragraph => {
                let mut inlines = self.inlines(&node.content);
                if tight {
                    Block::Plain(inlines)
                } else if self.ctx.ext.implicit_figures
                    && let [Inline::Image(attr, alt, _)] = inlines.as_mut_slice()
                    && !alt.is_empty()
                {
                    Block::Figure(
                        Attr {
                            identifier: std::mem::take(&mut attr.identifier),
                            ..Attr::empty()
                        },
                        Caption {
                            short: None,
                            long: vec![Block::Plain(alt.clone())],
                        },
                        vec![Block::Plain(inlines)],
                    )
                } else {
                    Block::Para(inlines)
                }
            }
            Kind::Heading(level) => {
                let (content, attr) = if self.ctx.ext.attributes {
                    split_trailing_attributes(&node.content)
                } else {
                    (node.content.as_str(), Attr::empty())
                };
                Block::Header(i64::from(*level), attr, self.inlines(content))
            }
            Kind::ThematicBreak => Block::HorizontalRule,
            Kind::CodeBlock(CodeFence { fence, info }) => {
                let text = node.content.strip_suffix('\n').unwrap_or(&node.content);
                let info = info.trim();
                if self.ctx.ext.raw_attribute
                    && fence.is_some()
                    && let Some((format, consumed)) = parse_raw_attribute(info)
                    && consumed == info.len()
                {
                    return Some(Block::RawBlock(format, node.content.clone()));
                }
                let (info, mut attr) = if self.ctx.ext.attributes {
                    split_code_attributes(info)
                } else {
                    (info, Attr::empty())
                };
                let language = unescape(info)
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                if self.ctx.ext.tex_math_gfm && language == "math" && attr == Attr::empty() {
                    return Some(Block::Para(vec![Inline::Math(
                        MathType::DisplayMath,
                        text.trim_end().to_owned(),
                    )]));
                }
                if !language.is_empty() {
                    attr.classes.push(language);
                }
                Block::CodeBlock(attr, text.to_owned())
            }
            Kind::HtmlBlock(_) => Block::RawBlock("html".into(), node.content.clone()),
            Kind::BlockQuote => Block::BlockQuote(self.children(index, false)),
            Kind::FencedDiv(_, _, attr) => Block::Div(attr.clone(), self.children(index, false)),
            Kind::DefinitionList => {
                let mut items: Vec<(Vec<Inline>, Vec<Vec<Block>>)> = Vec::new();
                for &child in &node.children {
                    match &self.tree.nodes[child].kind {
                        Kind::DefinitionTerm => {
                            items.push((self.inlines(&self.tree.nodes[child].content), Vec::new()))
                        }
                        Kind::Definition(_, tight) => {
                            if let Some((_, definitions)) = items.last_mut() {
                                definitions.push(self.children(child, *tight));
                            }
                        }
                        _ => {}
                    }
                }
                Block::DefinitionList(items)
            }
            Kind::Alert(kind) => {
                let (class, title) = match kind {
                    AlertKind::Note => ("note", "Note"),
                    AlertKind::Tip => ("tip", "Tip"),
                    AlertKind::Important => ("important", "Important"),
                    AlertKind::Warning => ("warning", "Warning"),
                    AlertKind::Caution => ("caution", "Caution"),
                };
                let mut blocks = vec![Block::Div(
                    Attr {
                        identifier: String::new(),
                        classes: vec!["title".into()],
                        key_values: Vec::new(),
                    },
                    vec![Block::Para(vec![Inline::Str(title.into())])],
                )];
                blocks.extend(self.children(index, false));
                Block::Div(
                    Attr {
                        identifier: String::new(),
                        classes: vec![class.into()],
                        key_values: Vec::new(),
                    },
                    blocks,
                )
            }
            Kind::List(data) => {
                let items: Vec<Vec<Block>> = node
                    .children
                    .iter()
                    .map(|item| self.list_item(*item, data.tight))
                    .collect();
                match data.kind {
                    ListKind::Bullet(_) => Block::BulletList(items),
                    ListKind::Ordered(style, delimiter) => Block::OrderedList(
                        ListAttributes {
                            start: i64::try_from(data.start).unwrap_or(i64::MAX),
                            style,
                            delimiter,
                        },
                        items,
                    ),
                }
            }
            Kind::Table(table) => {
                let columns = table.alignments.len();
                let row = |cells: &[String]| Row {
                    attr: Attr::empty(),
                    cells: (0..columns)
                        .map(|column| {
                            let inlines = cells
                                .get(column)
                                .map(|cell| self.inlines(cell))
                                .unwrap_or_default();
                            Cell {
                                attr: Attr::empty(),
                                alignment: Alignment::Default,
                                row_span: 1,
                                column_span: 1,
                                blocks: if inlines.is_empty() {
                                    Vec::new()
                                } else {
                                    vec![Block::Plain(inlines)]
                                },
                            }
                        })
                        .collect(),
                };
                Block::Table(Box::new(Table {
                    attr: Attr::empty(),
                    caption: Caption {
                        short: None,
                        long: Vec::new(),
                    },
                    columns: table
                        .alignments
                        .iter()
                        .map(|alignment| ColumnSpec {
                            alignment: *alignment,
                            width: None,
                        })
                        .collect(),
                    head: TableHead {
                        attr: Attr::empty(),
                        rows: vec![row(&table.header)],
                    },
                    bodies: vec![TableBody {
                        attr: Attr::empty(),
                        row_head_columns: 0,
                        intermediate_head: Vec::new(),
                        body_rows: table.rows.iter().map(|cells| row(cells)).collect(),
                    }],
                    foot: TableFoot {
                        attr: Attr::empty(),
                        rows: Vec::new(),
                    },
                }))
            }
        })
    }

    fn list_item(&self, item: usize, tight: bool) -> Vec<Block> {
        let mut blocks = self.children(item, tight);
        if let Kind::Item(_, Some(checked)) = &self.tree.nodes[item].kind {
            let checkbox = Inline::Str(if *checked { "\u{2612}" } else { "\u{2610}" }.into());
            match blocks.first_mut() {
                Some(Block::Plain(inlines) | Block::Para(inlines)) => {
                    inlines.insert(0, Inline::Space);
                    inlines.insert(0, checkbox);
                }
                _ => blocks.insert(0, Block::Plain(vec![checkbox])),
            }
        }
        blocks
    }
}

/// Apply a preceding attribute line: merged into headings, code, tables and divs,
/// otherwise through a `wrapper` div.
fn attach_block_attributes(kind: &Kind, block: Block, mut attr: Attr) -> Block {
    let own = match (kind, block) {
        (_, Block::Header(level, own, content)) => {
            append_attributes(&mut attr, own);
            return Block::Header(level, attr, content);
        }
        (Kind::CodeBlock(_), Block::CodeBlock(own, text)) => {
            append_attributes(&mut attr, own);
            return Block::CodeBlock(attr, text);
        }
        (Kind::FencedDiv(..) | Kind::Alert(_), Block::Div(own, content)) => {
            append_attributes(&mut attr, own);
            return Block::Div(attr, content);
        }
        (_, Block::Table(mut table)) => {
            append_attributes(&mut attr, std::mem::replace(&mut table.attr, Attr::empty()));
            table.attr = attr;
            return Block::Table(table);
        }
        (_, other) => other,
    };
    attr.key_values.insert(0, ("wrapper".into(), "1".into()));
    Block::Div(attr, vec![own])
}

/// Split a heading's trailing ` {attributes}` from its text.
fn split_trailing_attributes(content: &str) -> (&str, Attr) {
    let trimmed = content.trim_end();
    for (start, _) in trimmed
        .match_indices('{')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        if start == 0 || !trimmed[..start].ends_with([' ', '\t']) {
            continue;
        }
        if let Some((attr, consumed)) = parse_attributes(&trimmed[start..])
            && start + consumed == trimmed.len()
        {
            return (trimmed[..start].trim_end(), attr);
        }
    }
    (content, Attr::empty())
}

/// A fenced code info string is either `{attributes}` or `language {attributes}`.
fn split_code_attributes(info: &str) -> (&str, Attr) {
    let attribute_start = if info.starts_with('{') {
        0
    } else {
        let word = info.find(char::is_whitespace).unwrap_or(info.len());
        word + (info[word..].len() - info[word..].trim_start().len())
    };
    match parse_attributes(&info[attribute_start..]) {
        Some((attr, consumed)) if attribute_start + consumed == info.len() => {
            (info[..attribute_start].trim_end(), attr)
        }
        _ => (info, Attr::empty()),
    }
}

/// GitHub-style identifiers: lowercase, drop punctuation, spaces become `-`.
/// Explicit heading and attribute-line identifiers are reserved first, so a later `{#h}` still pushes an
/// earlier automatic `h` to `h-1`; suffixed candidates are not rechecked, as in Pandoc.
fn assign_identifiers(blocks: &mut [Block], reserved: Vec<String>, ascii_only: bool) {
    let mut used: HashMap<String, usize> = HashMap::new();
    let mut headers = Vec::new();
    visit_headers(blocks, &mut |attr, _| headers.push(attr.identifier.clone()));
    for identifier in headers.into_iter().chain(reserved) {
        if !identifier.is_empty() {
            *used.entry(identifier).or_insert(0) += 1;
        }
    }
    visit_headers(blocks, &mut |attr, inlines| {
        if attr.identifier.is_empty() {
            let text = plain_text(inlines);
            let base = if ascii_only {
                use crate::tiki::identifiers::{IdentifierOptions, inline_list_to_identifier};
                inline_list_to_identifier(
                    IdentifierOptions {
                        auto: true,
                        gfm: true,
                        ascii: true,
                    },
                    &[Inline::Str(text)],
                )
            } else {
                gfm_identifier(&text)
            };
            let count = used.entry(base.clone()).or_insert(0);
            attr.identifier = if *count == 0 {
                base
            } else {
                format!("{base}-{count}")
            };
            *count += 1;
        }
    });
}

fn visit_headers(blocks: &mut [Block], visit: &mut impl FnMut(&mut Attr, &[Inline])) {
    for block in blocks {
        match block {
            Block::Header(_, attr, inlines) => visit(attr, inlines),
            Block::BlockQuote(children) | Block::Div(_, children) => {
                visit_headers(children, visit);
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    visit_headers(item, visit);
                }
            }
            Block::DefinitionList(items) => {
                for (_, definitions) in items {
                    for definition in definitions {
                        visit_headers(definition, visit);
                    }
                }
            }
            _ => {}
        }
    }
}

fn gfm_identifier(text: &str) -> String {
    super::emoji::spell_aliases(text)
        .to_lowercase()
        .chars()
        .filter_map(|ch| {
            if ch.is_whitespace() {
                Some('-')
            } else if ch.is_alphanumeric() || matches!(ch, '_' | '-') {
                Some(ch)
            } else {
                None
            }
        })
        .collect()
}

fn plain_text(inlines: &[Inline]) -> String {
    let mut text = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(value) | Inline::Code(_, value) | Inline::Math(_, value) => {
                text.push_str(value);
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => text.push(' '),
            // Identifiers spell emoji by alias, as GitHub does.
            Inline::Span(attr, _) if attr.classes.iter().any(|class| class == "emoji") => {
                if let Some((_, alias)) =
                    attr.key_values.iter().find(|(key, _)| key == "data-emoji")
                {
                    text.push_str(alias);
                }
            }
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
            | Inline::Span(_, children) => text.push_str(&plain_text(children)),
            Inline::RawInline(..) | Inline::Note(_) => {}
        }
    }
    text
}
