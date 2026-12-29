//! CommonMark, `commonmark_x` and GFM input: profile extensions, block-tree
//! conversion to the document model, metadata blocks and heading identifiers.
use super::Profile;
use super::attributes::{
    append_attributes, parse_attributes, parse_raw_attribute, prepend_attributes,
};
use super::blocks::{
    AlertKind, BlockTree, CodeFence, Kind, ListKind, MAX_BLOCK_DEPTH, Node, parse_blocks,
    table_row_cells,
};
use super::inlines::{InlineContext, MAX_INLINE_DEPTH, parse_inlines};
use super::scan::{LinkRefDefinition, normalize_label, unescape};
use super::source_pos::{Places, Point, SourceNames};
use crate::md::yaml;
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tiki::identifiers::{IdentifierOptions, inline_list_to_identifier};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, ListAttributes, MathType,
    MetaValue, Row, Table, TableBody, TableFoot, TableHead,
};
use folio_core::resource::ConversionContext;
use std::collections::{BTreeMap, HashMap};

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
    pub sourcepos: bool,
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
    fn new(known: &crate::extensions::Extensions, options: &FormatOptions) -> Self {
        let has = |name| known.has(name);
        Self {
            preserve_tabs: options.preserve_tabs,
            tab_stop: options.tab_stop,
            alerts: has("alerts"),
            ascii_identifiers: has("ascii_identifiers"),
            attributes: has("attributes"),
            autolink_bare_uris: has("autolink_bare_uris"),
            bracketed_spans: has("bracketed_spans"),
            definition_lists: has("definition_lists"),
            east_asian_line_breaks: has("east_asian_line_breaks"),
            emoji: has("emoji"),
            fancy_lists: has("fancy_lists"),
            fenced_divs: has("fenced_divs"),
            footnotes: has("footnotes"),
            gfm_auto_identifiers: has("gfm_auto_identifiers"),
            hard_line_breaks: has("hard_line_breaks"),
            implicit_figures: has("implicit_figures"),
            implicit_header_references: has("implicit_header_references"),
            pipe_tables: has("pipe_tables"),
            raw_attribute: has("raw_attribute"),
            rebase_relative_paths: has("rebase_relative_paths"),
            smart: has("smart"),
            sourcepos: has("sourcepos"),
            strikeout: has("strikeout"),
            subscript: has("subscript"),
            superscript: has("superscript"),
            task_lists: has("task_lists"),
            tex_math_dollars: has("tex_math_dollars"),
            tex_math_gfm: has("tex_math_gfm"),
            wikilinks_title_after_pipe: has("wikilinks_title_after_pipe"),
            wikilinks_title_before_pipe: has("wikilinks_title_before_pipe"),
            yaml_metadata_block: has("yaml_metadata_block"),
        }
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
        let known = crate::extensions::Extensions::of_reader(name, options)?;
        Ok(Extensions::new(&known, options))
    }
}

impl Reader for CommonMarkReader {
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
        // The blank line after the last of several inputs is the line end that
        // `normalize_source` keeps after a single one.
        let source = match context.input_lines() {
            [] => source,
            _ => source.strip_suffix('\n').unwrap_or(source),
        };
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
        let mut names = SourceNames::default();
        if extensions.sourcepos || context.input_lines().len() > 1 {
            names.inputs = input_names(context);
        }
        if extensions.yaml_metadata_block
            && let Some((yaml_text, length)) = yaml::metadata_block(&source)
        {
            let entries = yaml::mapping(yaml_text).map_err(|error| {
                FormatError::new(name, format!("Error parsing YAML metadata: {error}"))
            })?;
            // A block whose YAML is not a mapping is ordinary CommonMark text.
            if let Some(entries) = entries {
                let extensions = Extensions {
                    sourcepos: false,
                    ..extensions
                };
                for (key, value) in entries {
                    let value = meta_value(value, &extensions)
                        .map_err(|error| FormatError::new(name, error))?;
                    document.metadata.insert(key, value);
                }
                body = &source[length..];
                names.skipped_lines = source[..length].matches('\n').count();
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
        document.blocks = parse_normalized_document_blocks(body, &extensions, link_base, &names)
            .map_err(|error| FormatError::new(name, error))?;
        if options.reading.strip_comments {
            crate::walk::strip_comments(&mut document.blocks);
        }
        crate::md::media::resolve_embedded_images(&mut document, context, name)?;
        if extensions.east_asian_line_breaks {
            super::east_asian::remove_soft_breaks(&mut document);
        }
        Ok(document)
    }
}

/// The first line and the name of each input; standard input has none.
fn input_names(context: &ConversionContext) -> Vec<(usize, String)> {
    let name = |name: &str| if name == "-" { "" } else { name }.to_owned();
    match context.input_lines() {
        [] => vec![(0, name(context.source().unwrap_or_default()))],
        inputs => inputs
            .iter()
            .map(|(line, input)| (*line, name(input)))
            .collect(),
    }
}

fn meta_value(value: yaml::Value, extensions: &Extensions) -> Result<MetaValue, String> {
    Ok(match value {
        yaml::Value::Null => MetaValue::String(String::new()),
        yaml::Value::Bool(value) => MetaValue::Bool(value),
        yaml::Value::Sequence(items) => MetaValue::List(
            items
                .into_iter()
                .map(|item| meta_value(item, extensions))
                .collect::<Result<_, _>>()?,
        ),
        yaml::Value::Mapping(entries) => MetaValue::Map(
            entries
                .into_iter()
                .map(|(key, value)| Ok((key, meta_value(value, extensions)?)))
                .collect::<Result<BTreeMap<_, _>, String>>()?,
        ),
        yaml::Value::Number(number) => MetaValue::Inlines(vec![Inline::Str(number)]),
        yaml::Value::Text(text) => {
            let mut blocks = parse_document_blocks(text.trim_start_matches(' '), extensions, None)?;
            if text.trim_end_matches([' ', '\t']).ends_with('\n') {
                MetaValue::Blocks(blocks)
            } else {
                if let Some(Block::RawBlock(_, html)) = blocks.last_mut() {
                    html.truncate(html.trim_end_matches('\n').len());
                }
                MetaValue::Inlines(crate::xml_doc::blocks_to_inlines(&blocks))
            }
        }
    })
}

/// Apply the line and tab filters before composing the full CommonMark source.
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
    // The filter that expands tabs also completes the last line.
    if preserve_tabs && !source.ends_with('\n') {
        normalized.pop();
    }
    let nfc = icu_normalizer::ComposingNormalizerBorrowed::new_nfc();
    match nfc.normalize(&normalized) {
        std::borrow::Cow::Borrowed(_) => Ok(normalized),
        std::borrow::Cow::Owned(composed) if composed.len() <= MAX_NORMALIZED_SOURCE_BYTES => {
            Ok(composed)
        }
        std::borrow::Cow::Owned(_) => {
            Err("normalized commonmark input exceeds the 128 MiB source limit".into())
        }
    }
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
    parse_normalized_document_blocks(&source, extensions, link_base, &SourceNames::default())
}

fn parse_normalized_document_blocks(
    source: &str,
    extensions: &Extensions,
    link_base: Option<&str>,
    names: &SourceNames,
) -> Result<Vec<Block>, String> {
    let tree = parse_blocks(source, extensions, names);
    if tree.depth_exceeded {
        return Err(format!("block nesting limit {MAX_BLOCK_DEPTH} exceeded"));
    }
    let mut blocks = convert_tree(&tree, extensions, &tree.references, link_base, names)?;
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
        if key.is_empty() || references.contains_key(&key) {
            continue;
        }
        references.insert(
            key,
            LinkRefDefinition {
                label,
                url: format!("#{identifier}"),
                title: String::new(),
                attr: Attr::empty(),
            },
        );
        added = true;
    }
    if added {
        convert_tree(&tree, extensions, &references, link_base, names)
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
    names: &SourceNames,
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
        names,
        attribute_ids: Default::default(),
    };
    for (node, label) in footnote_definitions(tree) {
        if !footnotes.contains_key(label) {
            let blocks = footnote_converter.children(node, false);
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
        names,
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
    names: &'a SourceNames,
    /// Identifiers given by attribute lines; automatic heading IDs avoid them.
    attribute_ids: std::cell::RefCell<Vec<String>>,
}

impl Converter<'_> {
    /// The inlines of a block's text, of which `text` is the start.
    fn inlines(&self, node: &Node, text: &str) -> Vec<Inline> {
        let places = node
            .source
            .as_deref()
            .map(|source| Places::of_block(self.names, source, text));
        parse_inlines(text, &self.ctx, places)
    }

    fn children(&self, node: usize, tight: bool) -> Vec<Block> {
        self.children_after(node, tight, None)
    }

    /// The blocks in a container, the first of which takes `pending` attributes.
    fn children_after(&self, node: usize, tight: bool, mut pending: Option<Attr>) -> Vec<Block> {
        let mut blocks = Vec::new();
        for &child in &self.tree.nodes[node].children {
            if let Kind::AttributeBlock(attr) = &self.tree.nodes[child].kind {
                pending = Some(attr.clone());
                continue;
            }
            let Some(block) = self.block(child, tight) else {
                // A definition swallows a preceding attribute line.
                if matches!(
                    self.tree.nodes[child].kind,
                    Kind::FootnoteDefinition(_) | Kind::ReferenceDefinitions
                ) {
                    pending = trailing_attributes(self.tree, child).cloned();
                }
                continue;
            };
            let block = match self.tree.nodes[child].source.as_deref() {
                Some(source) => self.names.ranged_block(block, source),
                None => block,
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
            pending = trailing_attributes(self.tree, child).cloned();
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
            | Kind::ReferenceDefinitions
            | Kind::Definition(..) => return None,
            Kind::Paragraph => {
                let mut inlines = self.inlines(node, &node.content);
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
                Block::Header(i64::from(*level), attr, self.inlines(node, content))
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
                if self.ctx.ext.tex_math_gfm
                    && language == "math"
                    && attr == Attr::empty()
                    // The range is an attribute too, and Pandoc leaves such code alone.
                    && !self.ctx.ext.sourcepos
                {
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
                let mut is_loose = false;
                for &child in &node.children {
                    match &self.tree.nodes[child].kind {
                        Kind::DefinitionTerm => {
                            is_loose = false;
                            let term = &self.tree.nodes[child];
                            items.push((self.inlines(term, &term.content), Vec::new()))
                        }
                        Kind::Definition(_, tight) => {
                            is_loose |= !tight;
                            if let Some((_, definitions)) = items.last_mut() {
                                definitions.push(self.children(child, !is_loose));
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
                    .enumerate()
                    .map(|(index, item)| {
                        let previous = index.checked_sub(1).map(|index| node.children[index]);
                        let pending = previous
                            .and_then(|previous| trailing_attributes(self.tree, previous).cloned());
                        self.list_item(*item, data.tight, pending)
                    })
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
                let row = |index: usize, cells: &[String]| {
                    let source = node
                        .source
                        .as_deref()
                        .and_then(|source| source.rows.get(index));
                    let places = source.map(|(start, line)| self.cell_places(*start, line));
                    let blocks = |column: usize| {
                        let cell = cells.get(column)?;
                        let places = places.as_ref().and_then(|places| places.get(column));
                        let inlines = parse_inlines(cell, &self.ctx, places.cloned());
                        (!inlines.is_empty()).then(|| vec![Block::Plain(inlines)])
                    };
                    Row {
                        attr: Attr::empty(),
                        cells: (0..crate::table_fill::row_width(cells.len(), columns))
                            .map(|column| Cell {
                                attr: Attr::empty(),
                                alignment: Alignment::Default,
                                row_span: 1,
                                column_span: 1,
                                blocks: blocks(column).unwrap_or_default(),
                            })
                            .collect(),
                    }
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
                        rows: vec![row(0, &table.header)],
                    },
                    bodies: vec![TableBody {
                        attr: Attr::empty(),
                        row_head_columns: 0,
                        intermediate_head: Vec::new(),
                        body_rows: (1..)
                            .zip(&table.rows)
                            .map(|(index, cells)| row(index, cells))
                            .collect(),
                    }],
                    foot: TableFoot {
                        attr: Attr::empty(),
                        rows: Vec::new(),
                    },
                }))
            }
        })
    }

    /// The source places of the cells of a table row.
    fn cell_places(&self, start: Point, line: &str) -> Vec<Places<'_>> {
        let mut point = start;
        let mut rest = 0;
        table_row_cells(line)
            .into_iter()
            .map(|cell| {
                let offset = cell.start;
                point = point.after(&line[rest..offset]);
                rest = offset;
                Places::of_cell(self.names, point, &line[cell])
            })
            .collect()
    }

    fn list_item(&self, item: usize, tight: bool, pending: Option<Attr>) -> Vec<Block> {
        let mut blocks = self.children_after(item, tight, pending);
        if let Kind::Item(_, Some(checked)) = &self.tree.nodes[item].kind {
            let checkbox = Inline::Str(if *checked { "\u{2612}" } else { "\u{2610}" }.into());
            let first = match blocks.first_mut() {
                // A paragraph with a source range is in a div.
                Some(Block::Div(_, blocks)) if self.ctx.ext.sourcepos => blocks.first_mut(),
                first => first,
            };
            match first {
                Some(Block::Plain(inlines)) if inlines.is_empty() => {
                    blocks[0] = Block::Plain(vec![checkbox]);
                }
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
        // The wrapper div of a source range takes the attributes.
        (kind, Block::Div(mut own, content))
            if !matches!(kind, Kind::FencedDiv(..) | Kind::Alert(_)) =>
        {
            prepend_attributes(&mut own, attr);
            return Block::Div(own, content);
        }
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

/// The attributes at the end of a fenced code info string, and the text before.
fn split_code_attributes(info: &str) -> (&str, Attr) {
    info.match_indices('{')
        .find_map(|(start, _)| {
            let (attr, consumed) = parse_attributes(&info[start..])?;
            (start + consumed == info.len()).then(|| (info[..start].trim_end(), attr))
        })
        .unwrap_or((info, Attr::empty()))
}

/// Attributes at the end of a container, which have no block there and so go to
/// the next one after it.
fn trailing_attributes(tree: &BlockTree, mut node: usize) -> Option<&Attr> {
    while let Some(last) = tree.nodes[node].children.last() {
        node = *last;
    }
    match &tree.nodes[node].kind {
        Kind::AttributeBlock(attr) => Some(attr),
        _ => None,
    }
}

/// Every footnote definition, also those inside other blocks.
fn footnote_definitions(tree: &BlockTree) -> Vec<(usize, &String)> {
    let mut found = Vec::new();
    let mut open = vec![BlockTree::ROOT];
    while let Some(node) = open.pop() {
        if let Kind::FootnoteDefinition(label) = &tree.nodes[node].kind {
            found.push((node, label));
        }
        open.extend(tree.nodes[node].children.iter().rev());
    }
    found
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
            let base = inline_list_to_identifier(
                IdentifierOptions {
                    auto: true,
                    gfm: true,
                    ascii: ascii_only,
                },
                inlines,
            );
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
