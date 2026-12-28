//! The djot document tree produced by the block and inline parsers, before
//! Pandoc's conversion rules are applied.
use super::attr::Attr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SourcePos {
    pub(super) start_line: u32,
    pub(super) start_column: u32,
    pub(super) end_line: u32,
    pub(super) end_column: u32,
}

impl SourcePos {
    pub(super) fn display(self) -> String {
        format!(
            "{}:{}-{}:{}",
            self.start_line, self.start_column, self.end_line, self.end_column
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Inline {
    pub(super) attr: Attr,
    pub(super) source_pos: Option<SourcePos>,
    pub(super) kind: InlineKind,
}

impl Inline {
    pub(super) fn new(kind: InlineKind) -> Self {
        Self {
            attr: Attr::default(),
            source_pos: None,
            kind,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Container {
    Emph,
    Strong,
    Highlight,
    Insert,
    Delete,
    Superscript,
    Subscript,
    Span,
    DoubleQuoted,
    SingleQuoted,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    Direct(String),
    Reference(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum InlineKind {
    Str(String),
    SoftBreak,
    HardBreak,
    NonBreakingSpace,
    Nested(Container, Vec<Inline>),
    Verbatim(String),
    Math { display: bool, text: String },
    RawInline { format: String, text: String },
    Symbol(String),
    Link(Vec<Inline>, Target),
    Image(Vec<Inline>, Target),
    UrlLink(String),
    EmailLink(String),
    FootnoteReference(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Block {
    pub(super) attr: Attr,
    pub(super) source_pos: Option<SourcePos>,
    pub(super) kind: BlockKind,
}

impl Block {
    pub(super) fn new(attr: Attr, kind: BlockKind) -> Self {
        Self {
            attr,
            source_pos: None,
            kind,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Alignment {
    Default,
    Left,
    Right,
    Center,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Cell {
    pub(super) head: bool,
    pub(super) alignment: Alignment,
    pub(super) inlines: Vec<Inline>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OrderedStyle {
    Decimal,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OrderedDelim {
    Period,
    OneParen,
    TwoParens,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum ListKind {
    Bullet,
    Ordered {
        style: OrderedStyle,
        delim: OrderedDelim,
        start: i64,
    },
    /// Each item's completion flag.
    Task(Vec<bool>),
    Definition,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum BlockKind {
    Para(Vec<Inline>),
    Heading(usize, Vec<Inline>),
    Section(Vec<Block>),
    BlockQuote(Vec<Block>),
    CodeBlock {
        language: String,
        text: String,
    },
    RawBlock {
        format: String,
        text: String,
    },
    Div(Vec<Block>),
    List {
        kind: ListKind,
        tight: bool,
        items: Vec<Vec<Block>>,
    },
    ThematicBreak,
    Table {
        caption: Option<Vec<Block>>,
        rows: Vec<Vec<Cell>>,
    },
}
