//! Native output-only writers for the Pandoc BBCode dialects.
//!
//! The dialect table records syntax differences explicitly; in particular,
//! image attributes and inline-code wrappers are not shared assumptions.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, QuoteType, Table};
use folio_core::resource::ConversionContext;

#[derive(Clone, Copy)]
struct Dialect {
    name: &'static str,
    list: &'static str,
    image: ImageSyntax,
    code: CodeSyntax,
    table: TableSyntax,
    notes_rule: &'static str,
}

#[derive(Clone, Copy)]
enum ImageSyntax {
    Attributes,
    Alt,
    Bare,
    Omit,
}

#[derive(Clone, Copy)]
enum CodeSyntax {
    Bare,
    Code,
    NoParse,
    InlineCode,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TableSyntax {
    Tags,
    Placeholder,
}

// Keep each Pandoc writer's observed profile explicit and independently named.
const DIALECTS: [Dialect; 6] = [
    Dialect {
        name: "bbcode",
        list: "list",
        image: ImageSyntax::Attributes,
        code: CodeSyntax::Bare,
        table: TableSyntax::Tags,
        notes_rule: "* * *",
    },
    Dialect {
        name: "bbcode_fluxbb",
        list: "list",
        image: ImageSyntax::Alt,
        code: CodeSyntax::Bare,
        table: TableSyntax::Placeholder,
        notes_rule: "* * *",
    },
    Dialect {
        name: "bbcode_hubzilla",
        list: "ul",
        image: ImageSyntax::Attributes,
        code: CodeSyntax::Code,
        table: TableSyntax::Tags,
        notes_rule: "[hr]",
    },
    Dialect {
        name: "bbcode_phpbb",
        list: "list",
        image: ImageSyntax::Bare,
        code: CodeSyntax::Bare,
        table: TableSyntax::Placeholder,
        notes_rule: "* * *",
    },
    Dialect {
        name: "bbcode_steam",
        list: "list",
        image: ImageSyntax::Omit,
        code: CodeSyntax::NoParse,
        table: TableSyntax::Tags,
        notes_rule: "[hr]",
    },
    Dialect {
        name: "bbcode_xenforo",
        list: "list",
        image: ImageSyntax::Attributes,
        code: CodeSyntax::InlineCode,
        table: TableSyntax::Tags,
        notes_rule: "[hr]",
    },
];

pub struct BbcodeWriter(Dialect);

impl BbcodeWriter {
    pub fn for_name(name: &'static str) -> Self {
        let dialect = DIALECTS
            .iter()
            .find(|dialect| dialect.name == name)
            .copied()
            .expect("BBCode writer name has a declared dialect profile");
        Self(dialect)
    }
}

#[derive(Default)]
struct RenderState {
    notes: Vec<Vec<Block>>,
}

impl Writer for BbcodeWriter {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut output = String::new();
        let mut state = RenderState::default();
        write_blocks(&document.blocks, &self.0, &mut output, &mut state);
        if !state.notes.is_empty() {
            output.push_str("\n\n");
            output.push_str(self.0.notes_rule);
            output.push_str("\n\n");
            let mut index = 0;
            while index < state.notes.len() {
                if index > 0 {
                    output.push('\n');
                }
                let blocks = state.notes[index].clone();
                output.push('(');
                output.push_str(&(index + 1).to_string());
                output.push_str(") ");
                write_blocks(&blocks, &self.0, &mut output, &mut state);
                index += 1;
            }
        }
        output.push('\n');
        sink.write_main(output.as_bytes()).map_err(|error| {
            FormatError::new(self.0.name, format!("failed writing output: {error}"))
        })
    }
}

fn write_blocks(blocks: &[Block], dialect: &Dialect, out: &mut String, state: &mut RenderState) {
    let mut wrote_block = false;
    for block in blocks {
        if matches!(block, Block::RawBlock(_, _)) {
            continue;
        }
        if wrote_block {
            out.push_str("\n\n");
        }
        write_block(block, dialect, out, state);
        wrote_block = true;
    }
}

fn write_block(block: &Block, dialect: &Dialect, out: &mut String, state: &mut RenderState) {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => write_inlines(inlines, dialect, out, state),
        Block::Header(level, _, inlines) => {
            let (tag, close) = match level {
                1 => ("size=200", "size"),
                2 => ("size=150", "size"),
                3 => ("size=120", "size"),
                _ => ("b", "b"),
            };
            out.push('[');
            out.push_str(tag);
            out.push(']');
            write_inlines(inlines, dialect, out, state);
            out.push_str("[/");
            out.push_str(close);
            out.push(']');
        }
        Block::BlockQuote(blocks) => {
            out.push_str("[quote]\n");
            write_blocks(blocks, dialect, out, state);
            out.push_str("\n[/quote]");
        }
        Block::BulletList(items) => write_list(items, dialect, out, state),
        Block::OrderedList(_, items) => write_list(items, dialect, out, state),
        Block::CodeBlock(_, text) => {
            out.push_str("[code]\n");
            out.push_str(text);
            out.push_str("\n[/code]");
        }
        Block::LineBlock(lines) => {
            for (index, line) in lines.iter().enumerate() {
                if index > 0 {
                    out.push('\n');
                }
                write_inlines(line, dialect, out, state);
            }
        }
        Block::HorizontalRule => out.push_str("[hr][/hr]"),
        Block::Div(_, blocks) => write_blocks(blocks, dialect, out, state),
        Block::DefinitionList(items) => {
            for (index, (term, definitions)) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str("\n\n");
                }
                write_inlines(term, dialect, out, state);
                for definition in definitions {
                    out.push('\n');
                    write_blocks(definition, dialect, out, state);
                }
            }
        }
        Block::RawBlock(_, _) => {}
        Block::Table(table) => write_table(table, dialect, out, state),
        Block::Figure(_, caption, content) => {
            write_blocks(content, dialect, out, state);
            if !caption.long.is_empty() {
                if !content.is_empty() {
                    out.push('\n');
                }
                write_blocks(&caption.long, dialect, out, state);
            }
        }
    }
}

fn write_table(table: &Table, dialect: &Dialect, out: &mut String, state: &mut RenderState) {
    if dialect.table == TableSyntax::Placeholder {
        out.push_str("(TABLE)");
        return;
    }
    out.push_str("[table]\n");
    let rows = table
        .head
        .rows
        .iter()
        .chain(
            table
                .bodies
                .iter()
                .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
        )
        .chain(table.foot.rows.iter());
    let mut first_row = true;
    for row in rows {
        if !first_row {
            out.push('\n');
        }
        first_row = false;
        out.push_str("[tr]");
        let header = table
            .head
            .rows
            .iter()
            .any(|candidate| std::ptr::eq(candidate, row));
        let cell_tag = if header { "th" } else { "td" };
        for cell in &row.cells {
            out.push('[');
            out.push_str(cell_tag);
            out.push(']');
            write_blocks(&cell.blocks, dialect, out, state);
            out.push_str("[/");
            out.push_str(cell_tag);
            out.push(']');
        }
        out.push_str("[/tr]");
    }
    out.push_str("\n[/table]");
}

fn write_list(items: &[Vec<Block>], dialect: &Dialect, out: &mut String, state: &mut RenderState) {
    out.push('[');
    out.push_str(dialect.list);
    out.push_str("]\n");
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str("[*]");
        write_blocks(item, dialect, out, state);
    }
    out.push_str("\n[/");
    out.push_str(dialect.list);
    out.push(']');
}

fn write_inlines(inlines: &[Inline], dialect: &Dialect, out: &mut String, state: &mut RenderState) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => out.push_str(text),
            Inline::Space | Inline::SoftBreak => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            Inline::LineBreak => out.push('\n'),
            Inline::Emph(children) | Inline::Underline(children) => {
                styled("i", children, dialect, out, state)
            }
            Inline::Strong(children) | Inline::SmallCaps(children) => {
                styled("b", children, dialect, out, state)
            }
            Inline::Strikeout(children) => styled("s", children, dialect, out, state),
            Inline::Superscript(children) => styled("sup", children, dialect, out, state),
            Inline::Subscript(children) => styled("sub", children, dialect, out, state),
            Inline::Quoted(kind, children) => {
                let mark = if *kind == QuoteType::SingleQuote {
                    '\''
                } else {
                    '"'
                };
                out.push(mark);
                write_inlines(children, dialect, out, state);
                out.push(mark);
            }
            Inline::Cite(_, children) | Inline::Span(_, children) => {
                write_inlines(children, dialect, out, state)
            }
            Inline::Code(_, text) => match dialect.code {
                CodeSyntax::Bare => out.push_str(text),
                CodeSyntax::Code => {
                    out.push_str("[code]");
                    out.push_str(text);
                    out.push_str("[/code]");
                }
                CodeSyntax::NoParse => {
                    out.push_str("[noparse]");
                    out.push_str(text);
                    out.push_str("[/noparse]");
                }
                CodeSyntax::InlineCode => {
                    out.push_str("[icode]");
                    out.push_str(text);
                    out.push_str("[/icode]");
                }
            },
            Inline::Math(_, text) | Inline::RawInline(_, text) => out.push_str(text),
            Inline::Link(_, children, target) => {
                out.push_str("[url=");
                out.push_str(&target.url);
                out.push(']');
                write_inlines(children, dialect, out, state);
                out.push_str("[/url]");
            }
            Inline::Image(_, children, target) => {
                write_image(children, target, dialect, out, state)
            }
            Inline::Note(blocks) => {
                state.notes.push(blocks.clone());
                out.push('(');
                out.push_str(&state.notes.len().to_string());
                out.push(')');
            }
        }
    }
}

fn styled(
    tag: &str,
    children: &[Inline],
    dialect: &Dialect,
    out: &mut String,
    state: &mut RenderState,
) {
    out.push('[');
    out.push_str(tag);
    out.push(']');
    write_inlines(children, dialect, out, state);
    out.push_str("[/");
    out.push_str(tag);
    out.push(']');
}

fn write_image(
    children: &[Inline],
    target: &folio_core::model::Target,
    dialect: &Dialect,
    out: &mut String,
    state: &mut RenderState,
) {
    match dialect.image {
        ImageSyntax::Omit => {}
        ImageSyntax::Bare => {
            out.push_str("[img]");
            out.push_str(&target.url);
            out.push_str("[/img]");
        }
        ImageSyntax::Alt => {
            out.push_str("[img=");
            write_inlines(children, dialect, out, state);
            out.push(']');
            out.push_str(&target.url);
            out.push_str("[/img]");
        }
        ImageSyntax::Attributes => {
            out.push_str("[img");
            if !children.is_empty() {
                out.push_str(" alt=\"");
                write_inlines(children, dialect, out, state);
                out.push('"');
            }
            if !target.title.is_empty() {
                out.push_str(" title=\"");
                out.push_str(&target.title);
                out.push('"');
            }
            out.push(']');
            out.push_str(&target.url);
            out.push_str("[/img]");
        }
    }
}
