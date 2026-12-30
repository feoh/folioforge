//! Loss-aware, Pandoc-types 1.23.1.2-compatible document model.
//!
//! Constructor payloads follow the tagged `pandoc-types` 1.23.1.2 definition
//! (the version used by Pandoc 3.14); see `docs/design.md` for the compatibility
//! boundary. Ordered vectors are intentional for attributes and source
//! preservation. JSON encoding/decoding belongs to the interchange codec.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::{self, Read};
use std::sync::Arc;

/// A complete document, including side tables that are not part of Pandoc JSON.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub api_version: Vec<u64>,
    pub metadata: BTreeMap<String, MetaValue>,
    pub blocks: Vec<Block>,
    /// Source locations are kept separate from the AST to avoid changing format semantics.
    pub source_spans: BTreeMap<NodeId, SourceSpan>,
    /// References are separate from paths in the AST, which may be URLs or anchors.
    pub media_references: Vec<MediaReference>,
    pub media: MediaStore,
}

impl Document {
    pub fn empty() -> Self {
        Self {
            api_version: Vec::new(),
            metadata: BTreeMap::new(),
            blocks: Vec::new(),
            source_spans: BTreeMap::new(),
            media_references: Vec::new(),
            media: MediaStore::default(),
        }
    }

    /// Validate resource-policy invariants without rejecting legal AST shapes.
    pub fn validate(&self, limits: &ValidationLimits) -> Vec<Diagnostic> {
        self.validate_weight(limits, usize::MAX, usize::MAX)
    }

    /// [`Self::validate`], which also limits the grids of all tables to
    /// `max_cells`, since writers fill every row up to the width of its table,
    /// and all nodes to `max_weight` with the [`extra_nodes`] of some.
    pub(crate) fn validate_weight(
        &self,
        limits: &ValidationLimits,
        max_cells: usize,
        max_weight: usize,
    ) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();
        for (node, span) in &self.source_spans {
            if span.start_line == 0
                || span.start_column == 0
                || span.end_line == 0
                || span.end_column == 0
            {
                diagnostics.push(Diagnostic::new(
                    DiagnosticCode::InvalidSourceSpan,
                    format!(
                        "source span for node {} contains a zero-based coordinate",
                        node.0
                    ),
                ));
            } else if (span.end_line, span.end_column) < (span.start_line, span.start_column) {
                diagnostics.push(Diagnostic::new(
                    DiagnosticCode::InvalidSourceSpan,
                    format!("source span for node {} ends before it starts", node.0),
                ));
            }
        }

        for reference in &self.media_references {
            match self.media.get(&reference.digest) {
                Some(asset) if asset.logical_paths.contains(&reference.logical_path) => {}
                _ => diagnostics.push(Diagnostic::new(
                    DiagnosticCode::MissingMediaAsset,
                    format!(
                        "media reference {:?} has no matching stored asset",
                        reference.logical_path
                    ),
                )),
            }
        }

        let mut budget = Budget {
            nodes: limits.max_nodes,
            cells: max_cells,
            weight: max_weight,
        };
        for (index, block) in self.blocks.iter().enumerate() {
            validate_blocks(
                std::slice::from_ref(block),
                1,
                &format!("blocks[{index}]"),
                limits,
                &mut budget,
                &mut diagnostics,
            );
        }
        for (key, value) in &self.metadata {
            validate_meta(
                value,
                1,
                &format!("metadata[{key:?}]"),
                limits,
                &mut budget,
                &mut diagnostics,
            );
        }
        diagnostics
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NodeId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceSpan {
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MetaValue {
    Map(BTreeMap<String, MetaValue>),
    List(Vec<MetaValue>),
    Bool(bool),
    String(String),
    Inlines(Vec<Inline>),
    Blocks(Vec<Block>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attr {
    pub identifier: String,
    pub classes: Vec<String>,
    /// Keep key/value pairs ordered and do not collapse duplicate keys.
    pub key_values: Vec<(String, String)>,
}

impl Attr {
    pub fn empty() -> Self {
        Self {
            identifier: String::new(),
            classes: Vec::new(),
            key_values: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub url: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Citation {
    pub id: String,
    pub mode: CitationMode,
    pub prefix: Vec<Inline>,
    pub suffix: Vec<Inline>,
    pub note_number: i64,
    pub hash: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CitationMode {
    AuthorInText,
    SuppressAuthor,
    NormalCitation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QuoteType {
    SingleQuote,
    DoubleQuote,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MathType {
    DisplayMath,
    InlineMath,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Str(String),
    Emph(Vec<Inline>),
    Underline(Vec<Inline>),
    Strong(Vec<Inline>),
    Strikeout(Vec<Inline>),
    Superscript(Vec<Inline>),
    Subscript(Vec<Inline>),
    SmallCaps(Vec<Inline>),
    Quoted(QuoteType, Vec<Inline>),
    Cite(Vec<Citation>, Vec<Inline>),
    Code(Attr, String),
    Space,
    SoftBreak,
    LineBreak,
    Math(MathType, String),
    RawInline(String, String),
    Link(Attr, Vec<Inline>, Target),
    Image(Attr, Vec<Inline>, Target),
    Note(Vec<Block>),
    Span(Attr, Vec<Inline>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListNumberStyle {
    DefaultStyle,
    Example,
    Decimal,
    LowerRoman,
    UpperRoman,
    LowerAlpha,
    UpperAlpha,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListNumberDelimiter {
    DefaultDelim,
    Period,
    OneParen,
    TwoParens,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ListAttributes {
    pub start: i64,
    pub style: ListNumberStyle,
    pub delimiter: ListNumberDelimiter,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Alignment {
    Default,
    Left,
    Right,
    Center,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnSpec {
    pub alignment: Alignment,
    /// `None` represents Pandoc's `ColWidthDefault`; `Some` is a relative width.
    pub width: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Caption {
    pub short: Option<Vec<Inline>>,
    pub long: Vec<Block>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TableHead {
    pub attr: Attr,
    pub rows: Vec<Row>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TableBody {
    pub attr: Attr,
    pub row_head_columns: i64,
    pub intermediate_head: Vec<Row>,
    pub body_rows: Vec<Row>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TableFoot {
    pub attr: Attr,
    pub rows: Vec<Row>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub attr: Attr,
    pub cells: Vec<Cell>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub attr: Attr,
    pub alignment: Alignment,
    pub row_span: i64,
    pub column_span: i64,
    pub blocks: Vec<Block>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub attr: Attr,
    pub caption: Caption,
    pub columns: Vec<ColumnSpec>,
    pub head: TableHead,
    pub bodies: Vec<TableBody>,
    pub foot: TableFoot,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Plain(Vec<Inline>),
    Para(Vec<Inline>),
    LineBlock(Vec<Vec<Inline>>),
    CodeBlock(Attr, String),
    RawBlock(String, String),
    BlockQuote(Vec<Block>),
    OrderedList(ListAttributes, Vec<Vec<Block>>),
    BulletList(Vec<Vec<Block>>),
    DefinitionList(Vec<(Vec<Inline>, Vec<Vec<Block>>)>),
    Header(i64, Attr, Vec<Inline>),
    HorizontalRule,
    Table(Box<Table>),
    Figure(Attr, Caption, Vec<Block>),
    Div(Attr, Vec<Block>),
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ContentDigest(pub [u8; 32]);

#[derive(Clone, Debug, PartialEq)]
pub struct MediaAsset {
    /// Every logical name referring to these digest-deduplicated bytes.
    pub logical_paths: Vec<String>,
    pub digest: ContentDigest,
    pub media_type: Option<String>,
    pub bytes: Arc<[u8]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MediaReference {
    pub logical_path: String,
    pub digest: ContentDigest,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaStore {
    assets: HashMap<ContentDigest, MediaAsset>,
    /// Media types by logical path, where the asset's own is not enough: names
    /// of different types can share the same bytes.
    types: HashMap<String, String>,
    total_bytes: usize,
    max_total_bytes: Option<usize>,
}

impl MediaStore {
    pub fn with_limit(max_total_bytes: usize) -> Self {
        Self {
            assets: HashMap::new(),
            types: HashMap::new(),
            total_bytes: 0,
            max_total_bytes: Some(max_total_bytes),
        }
    }

    pub fn insert(&mut self, asset: MediaAsset) -> Result<(), Diagnostic> {
        if let Some(existing) = self.assets.get_mut(&asset.digest) {
            if existing.bytes.as_ref() != asset.bytes.as_ref() {
                return Err(Diagnostic::new(
                    DiagnosticCode::DigestCollision,
                    "different bytes share a media digest",
                ));
            }
            for path in asset.logical_paths {
                if !existing.logical_paths.contains(&path) {
                    existing.logical_paths.push(path);
                }
            }
            return Ok(());
        }
        let new_total = self
            .total_bytes
            .checked_add(asset.bytes.len())
            .ok_or_else(|| {
                Diagnostic::new(
                    DiagnosticCode::MediaLimitExceeded,
                    "media byte total overflow",
                )
            })?;
        if self.max_total_bytes.is_some_and(|limit| new_total > limit) {
            return Err(Diagnostic::new(
                DiagnosticCode::MediaLimitExceeded,
                "media store byte limit exceeded",
            ));
        }
        self.total_bytes = new_total;
        self.assets.insert(asset.digest, asset);
        Ok(())
    }

    pub fn get(&self, digest: &ContentDigest) -> Option<&MediaAsset> {
        self.assets.get(digest)
    }
    /// Give the type of what is stored under a name. The last one counts.
    pub fn set_type(&mut self, logical_path: String, media_type: String) {
        self.types.insert(logical_path, media_type);
    }
    pub fn type_of(&self, logical_path: &str) -> Option<&str> {
        self.types.get(logical_path).map(String::as_str)
    }
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }
    pub fn len(&self) -> usize {
        self.assets.len()
    }
    pub fn is_empty(&self) -> bool {
        self.assets.is_empty()
    }
}

/// Restrict a streaming read to an explicit byte quota.
pub struct BoundedReader<R> {
    inner: R,
    remaining: u64,
}
impl<R> BoundedReader<R> {
    pub fn new(inner: R, limit: u64) -> Self {
        Self {
            inner,
            remaining: limit,
        }
    }
    pub fn remaining(&self) -> u64 {
        self.remaining
    }
}
impl<R: Read> Read for BoundedReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 || buffer.is_empty() {
            return Ok(0);
        }
        let allowed = buffer
            .len()
            .min(self.remaining.min(usize::MAX as u64) as usize);
        let count = self.inner.read(&mut buffer[..allowed])?;
        self.remaining -= count as u64;
        Ok(count)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ValidationLimits {
    pub max_depth: usize,
    pub max_nodes: usize,
}
impl Default for ValidationLimits {
    fn default() -> Self {
        Self {
            max_depth: 512,
            max_nodes: 1_000_000,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticCode {
    InvalidEncoding,
    InvalidSourceSpan,
    MissingMediaAsset,
    InvalidTableSpan,
    NestingLimitExceeded,
    NodeLimitExceeded,
    DigestCollision,
    MediaLimitExceeded,
    InvalidResourceUri,
    ResourceDenied,
    /// The file is there and may be used, but reading it fails.
    ResourceUnreadable,
    ResourceNotFound,
    ResourceLimitExceeded,
    ResourceTimeout,
    MathConversionFallback,
    /// Code stays plain because a syntax definition is wrong.
    HighlightingFallback,
    /// A heading of this level was written in a form that does not mark it as
    /// one.
    HeadingFallback(usize),
    InvalidMediaPath,
    DataUriInvalid,
    ResourceCycle,
    /// The document has a mistake that its reader works around.
    SourceMistake,
    /// What a reader passes over. It is no warning, and recorded only if it is
    /// asked for.
    Information,
}
impl DiagnosticCode {
    /// Whether a conversion ran into one of its limits, and has to stop. A
    /// resource that fails in another way can be left out.
    pub fn is_limit(self) -> bool {
        matches!(
            self,
            Self::ResourceLimitExceeded | Self::MediaLimitExceeded | Self::ResourceTimeout
        )
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub code: DiagnosticCode,
    pub message: String,
    /// Identity of the document or resource that caused the diagnostic.
    pub source: Option<String>,
    /// Underlying I/O or parsing cause, when one exists.
    pub cause: Option<String>,
}
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(source) = &self.source {
            write!(f, "{source}: ")?;
        }
        write!(f, "{}", self.message)?;
        if let Some(cause) = &self.cause {
            write!(f, ": {cause}")?;
        }
        Ok(())
    }
}
impl std::error::Error for Diagnostic {}
impl Diagnostic {
    pub(crate) fn new(code: DiagnosticCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            source: None,
            cause: None,
        }
    }
    pub(crate) fn with_context(mut self, source: Option<&str>, cause: Option<String>) -> Self {
        self.source = source.map(str::to_owned);
        self.cause = cause;
        self
    }
}

/// How many more nodes the expensive parts of a document count as when its
/// memory is limited. A heading can become a chapter or slide with a file of
/// its own, and an empty table still has a head, a body and column styles.
pub mod extra_nodes {
    pub const HEADING: usize = 32;
    pub const TABLE: usize = 32;
    pub const ROW: usize = 3;
    pub const CELL: usize = 1;
}

/// What the rest of the document may still have.
struct Budget {
    nodes: usize,
    cells: usize,
    weight: usize,
}

impl Budget {
    /// Count what something takes beyond a node of its own.
    fn weigh(&mut self, nodes: usize, diagnostics: &mut Vec<Diagnostic>) -> bool {
        let Some(weight) = self.weight.checked_sub(nodes) else {
            report_once(
                "headings and tables take more memory than the limit allows",
                diagnostics,
            );
            return false;
        };
        self.weight = weight;
        true
    }
}

/// Report a node limit, unless that was the last thing reported.
fn report_once(message: &str, diagnostics: &mut Vec<Diagnostic>) {
    if !is_last_reported(DiagnosticCode::NodeLimitExceeded, diagnostics) {
        diagnostics.push(Diagnostic::new(DiagnosticCode::NodeLimitExceeded, message));
    }
}

fn is_last_reported(code: DiagnosticCode, diagnostics: &[Diagnostic]) -> bool {
    diagnostics.last().is_some_and(|last| last.code == code)
}

/// The outer part of a path. The path to what is nested too deeply has
/// thousands of characters.
fn outer_path(path: &str) -> String {
    const SHOWN: usize = 60;
    match path.char_indices().nth(SHOWN) {
        Some((end, _)) => format!("{}...", &path[..end]),
        None => path.to_owned(),
    }
}

fn visit(
    depth: usize,
    path: &str,
    limits: &ValidationLimits,
    budget: &mut Budget,
    diagnostics: &mut Vec<Diagnostic>,
) -> bool {
    if depth > limits.max_depth {
        // A document can be too deep in as many places as it has nodes.
        if !is_last_reported(DiagnosticCode::NestingLimitExceeded, diagnostics) {
            diagnostics.push(Diagnostic::new(
                DiagnosticCode::NestingLimitExceeded,
                format!(
                    "nesting limit exceeded: more than {} levels at {}",
                    limits.max_depth,
                    outer_path(path)
                ),
            ));
        }
        return false;
    }
    if budget.nodes == 0 {
        report_once("document node limit exceeded", diagnostics);
        return false;
    }
    budget.nodes -= 1;
    budget.weigh(1, diagnostics)
}
fn validate_inline(
    items: &[Inline],
    depth: usize,
    path: &str,
    limits: &ValidationLimits,
    budget: &mut Budget,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for (i, item) in items.iter().enumerate() {
        let p = format!("{path}[{i}]");
        if !visit(depth, &p, limits, budget, diagnostics) {
            return;
        }
        match item {
            Inline::Emph(v)
            | Inline::Underline(v)
            | Inline::Strong(v)
            | Inline::Strikeout(v)
            | Inline::Superscript(v)
            | Inline::Subscript(v)
            | Inline::SmallCaps(v)
            | Inline::Quoted(_, v)
            | Inline::Span(_, v) => validate_inline(v, depth + 1, &p, limits, budget, diagnostics),
            Inline::Cite(citations, v) => {
                for (j, citation) in citations.iter().enumerate() {
                    validate_inline(
                        &citation.prefix,
                        depth + 1,
                        &format!("{p}.citations[{j}].prefix"),
                        limits,
                        budget,
                        diagnostics,
                    );
                    validate_inline(
                        &citation.suffix,
                        depth + 1,
                        &format!("{p}.citations[{j}].suffix"),
                        limits,
                        budget,
                        diagnostics,
                    );
                }
                validate_inline(v, depth + 1, &p, limits, budget, diagnostics);
            }
            Inline::Link(_, v, _) | Inline::Image(_, v, _) => {
                validate_inline(v, depth + 1, &p, limits, budget, diagnostics)
            }
            Inline::Note(blocks) => {
                validate_blocks(blocks, depth + 1, &p, limits, budget, diagnostics)
            }
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
}
fn validate_blocks(
    blocks: &[Block],
    depth: usize,
    path: &str,
    limits: &ValidationLimits,
    budget: &mut Budget,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for (i, block) in blocks.iter().enumerate() {
        let p = format!("{path}[{i}]");
        if !visit(depth, &p, limits, budget, diagnostics) {
            return;
        }
        let extra = match block {
            Block::Header(..) => extra_nodes::HEADING,
            Block::Table(_) => extra_nodes::TABLE,
            _ => 0,
        };
        if !budget.weigh(extra, diagnostics) {
            return;
        }
        match block {
            Block::Plain(v) | Block::Para(v) | Block::Header(_, _, v) => {
                validate_inline(v, depth + 1, &p, limits, budget, diagnostics)
            }
            Block::LineBlock(lines) => {
                for (j, line) in lines.iter().enumerate() {
                    validate_inline(
                        line,
                        depth + 1,
                        &format!("{p}.lines[{j}]"),
                        limits,
                        budget,
                        diagnostics,
                    );
                }
            }
            Block::BlockQuote(v) | Block::Div(_, v) => {
                validate_blocks(v, depth + 1, &p, limits, budget, diagnostics)
            }
            Block::Figure(_, caption, blocks) => {
                if let Some(short) = &caption.short {
                    validate_inline(
                        short,
                        depth + 1,
                        &format!("{p}.caption.short"),
                        limits,
                        budget,
                        diagnostics,
                    );
                }
                validate_blocks(
                    &caption.long,
                    depth + 1,
                    &format!("{p}.caption.long"),
                    limits,
                    budget,
                    diagnostics,
                );
                validate_blocks(
                    blocks,
                    depth + 1,
                    &format!("{p}.content"),
                    limits,
                    budget,
                    diagnostics,
                );
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for (j, item) in items.iter().enumerate() {
                    validate_blocks(
                        item,
                        depth + 1,
                        &format!("{p}.items[{j}]"),
                        limits,
                        budget,
                        diagnostics,
                    );
                }
            }
            Block::DefinitionList(items) => {
                for (j, (term, definitions)) in items.iter().enumerate() {
                    validate_inline(
                        term,
                        depth + 1,
                        &format!("{p}.definitions[{j}].term"),
                        limits,
                        budget,
                        diagnostics,
                    );
                    for (k, definition) in definitions.iter().enumerate() {
                        validate_blocks(
                            definition,
                            depth + 1,
                            &format!("{p}.definitions[{j}][{k}]"),
                            limits,
                            budget,
                            diagnostics,
                        );
                    }
                }
            }
            Block::Table(table) => {
                let rows = table.head.rows.len()
                    + table.foot.rows.len()
                    + table
                        .bodies
                        .iter()
                        .map(|body| body.intermediate_head.len() + body.body_rows.len())
                        .sum::<usize>();
                match budget
                    .cells
                    .checked_sub(rows.saturating_mul(table.columns.len()))
                {
                    Some(cells) => budget.cells = cells,
                    None => diagnostics.push(Diagnostic::new(
                        DiagnosticCode::NodeLimitExceeded,
                        "tables have more cells than the limit allows",
                    )),
                }
                if let Some(short) = &table.caption.short {
                    validate_inline(
                        short,
                        depth + 1,
                        &format!("{p}.caption.short"),
                        limits,
                        budget,
                        diagnostics,
                    );
                }
                validate_blocks(
                    &table.caption.long,
                    depth + 1,
                    &format!("{p}.caption.long"),
                    limits,
                    budget,
                    diagnostics,
                );
                for (j, row) in table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|b| b.intermediate_head.iter().chain(&b.body_rows)),
                    )
                    .chain(&table.foot.rows)
                    .enumerate()
                {
                    let extra = extra_nodes::ROW + row.cells.len() * extra_nodes::CELL;
                    if !budget.weigh(extra, diagnostics) {
                        return;
                    }
                    for (k, cell) in row.cells.iter().enumerate() {
                        if cell.row_span <= 0 || cell.column_span <= 0 {
                            diagnostics.push(Diagnostic::new(
                                DiagnosticCode::InvalidTableSpan,
                                format!("table cell {j}:{k} has a nonpositive span"),
                            ));
                        }
                        validate_blocks(
                            &cell.blocks,
                            depth + 1,
                            &format!("{p}.rows[{j}].cells[{k}]"),
                            limits,
                            budget,
                            diagnostics,
                        );
                    }
                }
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
}
fn validate_meta(
    value: &MetaValue,
    depth: usize,
    path: &str,
    limits: &ValidationLimits,
    budget: &mut Budget,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if !visit(depth, path, limits, budget, diagnostics) {
        return;
    }
    match value {
        MetaValue::Map(entries) => {
            for (key, child) in entries {
                validate_meta(
                    child,
                    depth + 1,
                    &format!("{path}[{key:?}]"),
                    limits,
                    budget,
                    diagnostics,
                );
            }
        }
        MetaValue::List(items) => {
            for (i, child) in items.iter().enumerate() {
                validate_meta(
                    child,
                    depth + 1,
                    &format!("{path}[{i}]"),
                    limits,
                    budget,
                    diagnostics,
                );
            }
        }
        MetaValue::Inlines(items) => {
            validate_inline(items, depth + 1, path, limits, budget, diagnostics)
        }
        MetaValue::Blocks(items) => {
            validate_blocks(items, depth + 1, path, limits, budget, diagnostics)
        }
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
}
