//! Native AsciiDoc writers.
//!
//! `asciidoc` and `asciidoctor` target the current syntax. `asciidoc_legacy`
//! targets the original Python tool, which quotes, escapes code and marks
//! mathematics differently.

use crate::extensions::Extensions;
use crate::layout::blocks::{
    begins_with_ordered_marker, escape_uri, full_rows, is_punctuation, is_uri, soft_break,
    stays_in_section, stem, stringify, task_item, trim_inlines, wrap_columns,
};
use crate::layout::{Doc, Node, blankline, cat, cr, flush, nest, space, text};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template;
use crate::tiki::identifiers::{IdentifierOptions, IdentifierRegistry};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Document, Inline, ListAttributes, ListNumberStyle,
    MathType, QuoteType, Row, Table, Target,
};
use folio_core::resource::ConversionContext;

#[derive(Clone, Copy, Debug, Default)]
pub struct AsciiDocWriter;

#[derive(Clone, Copy, Debug, Default)]
pub struct AsciiDocLegacyWriter;

#[derive(Clone, Copy, Debug, Default)]
pub struct AsciidoctorWriter;

impl Writer for AsciiDocWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        write_document("asciidoc", document, options, sink)
    }
}

impl Writer for AsciiDocLegacyWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        write_document("asciidoc_legacy", document, options, sink)
    }
}

impl Writer for AsciidoctorWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        write_document("asciidoctor", document, options, sink)
    }
}

fn write_document(
    format: &str,
    document: &Document,
    options: &FormatOptions,
    sink: &mut dyn ArtifactSink,
) -> Result<(), FormatError> {
    let extensions = Extensions::of_writer(format, options);
    let mut state = State {
        options,
        legacy: format == "asciidoc_legacy",
        // The older dialects have no extension for it but do the same.
        automatic_identifiers: format != "asciidoc" || extensions.has("auto_identifiers"),
        identifier_options: extensions.identifiers(),
        identifiers: IdentifierRegistry::default(),
        bullet_level: 0,
        ordered_level: 0,
        list_level: 0,
        inner_definition: false,
        table_level: 0,
        has_math: false,
        inside_word: false,
        inside_styled: false,
        outermost: false,
    };
    let mut variables = template::begin(document, options, &mut state)?;
    state.outermost = true;
    let body = state.blocks(&document.blocks);
    if let Some(variables) = &mut variables {
        if !template::line_field(document, "title").is_empty()
            || !template::line_field(document, "date").is_empty()
            || !template::authors(document).is_empty()
        {
            variables.define("titleblock", true);
        }
        variables.define("math", state.has_math && !state.legacy);
    }
    let output = template::finish(format, options, variables, body)?;
    sink.write_main(output.as_bytes())
        .map_err(|error| FormatError::new(format, format!("failed writing output: {error}")))
}

template::fragment_writer!(State<'_>);

struct State<'a> {
    options: &'a FormatOptions,
    legacy: bool,
    automatic_identifiers: bool,
    identifier_options: IdentifierOptions,
    identifiers: IdentifierRegistry,
    bullet_level: usize,
    ordered_level: usize,
    /// Lists of any kind that hold the current block.
    list_level: usize,
    /// Definition lists inside definition lists use the other marker.
    inner_definition: bool,
    table_level: usize,
    has_math: bool,
    /// Formatting next to a word character needs doubled marks.
    inside_word: bool,
    inside_styled: bool,
    /// Whether headings open sections here, as they do outside lists,
    /// quotations and tables.
    outermost: bool,
}

const ADMONITIONS: &[&str] = &[
    "attention",
    "caution",
    "danger",
    "error",
    "hint",
    "important",
    "note",
    "sidebar",
    "tip",
    "warning",
];

impl State<'_> {
    fn blocks(&mut self, blocks: &[Block]) -> Doc {
        let mut whole = Doc::default();
        for block in blocks {
            whole.push(self.block(block));
        }
        whole
    }

    fn block(&mut self, block: &Block) -> Doc {
        let outermost = self.outermost;
        self.outermost = outermost && matches!(block, Block::Div(..));
        let contents = self.block_contents(block);
        self.outermost = outermost;
        contents
    }

    fn block_contents(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) => cat![self.inlines(inlines), blankline()],
            Block::Para(inlines) => {
                let contents = self.inlines(inlines);
                let guard = if needs_guard(&contents.render(None)) {
                    "{empty}"
                } else {
                    ""
                };
                cat![guard, contents, blankline()]
            }
            Block::LineBlock(lines) => {
                let mut contents = Doc::default();
                for line in lines {
                    if line.is_empty() {
                        contents.push(blankline());
                    } else {
                        contents.push(self.inlines(line).nowrap());
                        contents.push(cr());
                    }
                }
                cat!["[verse]", cr(), "--", cr(), contents, "--", blankline()]
            }
            Block::RawBlock(format, source) => {
                if format.eq_ignore_ascii_case("asciidoc") {
                    text(source)
                } else {
                    Doc::default()
                }
            }
            Block::HorizontalRule => cat![blankline(), "'''''", blankline()],
            Block::Header(level, attr, inlines) => {
                let contents = self.inlines(inlines).nowrap();
                let automatic = self.identifiers.register(
                    IdentifierOptions {
                        auto: true,
                        ..self.identifier_options
                    },
                    inlines,
                );
                let mut whole = Doc::default();
                let name = &attr.identifier;
                if !name.is_empty() && !(self.automatic_identifiers && *name == automatic) {
                    whole.push(format!("[[{name}]]"));
                    whole.push(cr());
                }
                let depth = usize::try_from(level.saturating_add(1))
                    .unwrap_or(0)
                    .min(512);
                cat![whole, "=".repeat(depth), " ", contents, blankline()]
            }
            Block::CodeBlock(attr, code) => {
                let (open, fence) = code_fence(attr);
                cat![
                    flush(cat![open, fence, cr(), text(code), cr(), fence]),
                    blankline()
                ]
            }
            Block::BlockQuote(blocks) => {
                let mut contents = self.blocks(blocks);
                if blocks
                    .iter()
                    .any(|block| matches!(block, Block::BlockQuote(_)))
                {
                    contents = cat!["--", cr(), contents, cr(), "--"];
                }
                cat!["____", cr(), contents.chomp(), cr(), "____", blankline()]
            }
            Block::BulletList(items) => {
                self.bullet_level += 1;
                self.list_level += 1;
                let marker = "*".repeat(self.bullet_level);
                let marked;
                let items = if self.legacy {
                    items
                } else {
                    marked = items.iter().map(|item| mark_task(item)).collect::<Vec<_>>();
                    &marked
                };
                let contents = self.items(&marker, items);
                self.bullet_level -= 1;
                self.list_level -= 1;
                cat![contents, blankline()]
            }
            Block::OrderedList(attributes, items) => {
                self.ordered_level += 1;
                self.list_level += 1;
                let marker = ".".repeat(self.ordered_level);
                let contents = self.items(&marker, items);
                self.ordered_level -= 1;
                self.list_level -= 1;
                cat![list_attributes(attributes), contents, blankline()]
            }
            Block::DefinitionList(items) => {
                let mut whole = Doc::default();
                self.list_level += 1;
                for (term, definitions) in items {
                    whole.push(self.definition(term, definitions));
                }
                self.list_level -= 1;
                cat![whole, blankline()]
            }
            Block::Div(attr, blocks) => self.div(attr, blocks),
            Block::Figure(attr, caption, content) => self.figure(attr, caption, content),
            Block::Table(table) => self.table(table),
        }
    }

    fn items(&mut self, marker: &str, items: &[Vec<Block>]) -> Doc {
        let mut whole = Doc::default();
        for item in items {
            whole.push(marker);
            whole.push(" ");
            whole.push(self.item(item));
            whole.push(cr());
        }
        whole
    }

    /// Join the blocks of a list item; all but nested lists are attached to
    /// it by a continuation line.
    fn item(&mut self, blocks: &[Block]) -> Doc {
        let mut whole = match blocks.first() {
            Some(Block::Plain(inlines) | Block::Para(inlines))
                if !matches!(
                    inlines.first(),
                    Some(Inline::Math(MathType::DisplayMath, _))
                ) =>
            {
                Doc::default()
            }
            _ => text("{blank}"),
        };
        let mut attached = false;
        let bare = whole.is_empty();
        for (index, block) in blocks.iter().enumerate() {
            let contents = self.block(block).chomp();
            match block {
                Block::BulletList(_) | Block::OrderedList(..) => {
                    // After a continuation only a blank line returns to the item.
                    let attributes = matches!(block, Block::OrderedList(attributes, _)
                        if !list_attributes(attributes).is_empty());
                    whole.push(if attached && !attributes {
                        blankline()
                    } else {
                        cr()
                    });
                    whole.push(contents);
                    attached = false;
                }
                _ if index == 0 && bare => whole = contents,
                Block::Plain(_) | Block::Para(_) if index == 0 => whole.push(contents),
                _ => {
                    attached = true;
                    // A formula that opens the block brings its own `+`.
                    let is_continued = matches!(
                        contents.nodes(),
                        [Node::Cr, Node::Text(mark), Node::Cr, ..] if mark == "+"
                    );
                    if !is_continued {
                        whole.push(cat![cr(), "+", cr()]);
                    }
                    whole.push(contents);
                }
            }
        }
        whole
    }

    fn definition(&mut self, term: &[Inline], definitions: &[Vec<Block>]) -> Doc {
        let label = self.inlines(term);
        let marker = if self.inner_definition { ";;" } else { "::" };
        self.inner_definition = !self.inner_definition;
        let mut contents = Doc::default();
        for (index, blocks) in definitions.iter().enumerate() {
            if index > 0 {
                contents.push(cat![cr(), "+", cr()]);
            }
            for (index, block) in blocks.iter().enumerate() {
                if index > 0 {
                    contents.push(cat![cr(), "+", cr()]);
                }
                contents.push(self.block(block).chomp());
            }
        }
        self.inner_definition = !self.inner_definition;
        cat![label, marker, cr(), nest(2, contents), cr()]
    }

    fn div(&mut self, attr: &Attr, blocks: &[Block]) -> Doc {
        if let Some((Block::Header(level, header, title), rest)) = blocks.split_first()
            && if self.outermost {
                !attr.identifier.is_empty()
                    && stays_in_section(*level, rest)
                    && !attr.classes.iter().any(|class| class == "cell")
            } else {
                attr.classes.first().is_some_and(|class| class == "section")
            }
        {
            let section = Attr {
                identifier: attr.identifier.clone(),
                ..header.clone()
            };
            let heading = self.block(&Block::Header(*level, section, title.clone()));
            return cat![heading, self.blocks(rest)];
        }
        let mut whole = Doc::default();
        if !attr.identifier.is_empty() {
            whole.push(format!("[[{}]]", attr.identifier));
            whole.push(cr());
        }
        let class = attr
            .classes
            .first()
            .filter(|class| ADMONITIONS.contains(&class.as_str()));
        let Some(class) = class else {
            whole.push(self.blocks(blocks));
            whole.push(blankline());
            return whole;
        };
        whole.push(format!("[{}]", class.to_uppercase()));
        whole.push(cr());
        let mut blocks = blocks;
        if let Some((Block::Div(title, contents), rest)) = blocks.split_first()
            && title.identifier.is_empty()
            && title.classes == ["title"]
        {
            let title = match contents.as_slice() {
                [Block::Plain(inlines) | Block::Para(inlines)] => stringify(inlines),
                _ => String::new(),
            };
            if !contents.is_empty() && title.to_lowercase() != *class {
                whole.push(cat![".", self.blocks(contents).chomp(), cr()]);
            }
            blocks = rest;
        }
        let fence = if class == "sidebar" { "****" } else { "====" };
        cat![
            whole,
            fence,
            cr(),
            self.blocks(blocks).chomp(),
            cr(),
            fence,
            blankline(),
        ]
    }

    /// Every image that stands alone gets the caption; other blocks stay as
    /// they are.
    fn figure(&mut self, attr: &Attr, caption: &Caption, content: &[Block]) -> Doc {
        let mut whole = Doc::default();
        for block in content {
            let Block::Plain(inlines) = block else {
                whole.push(self.block(block));
                continue;
            };
            let [Inline::Image(image_attr, alt, target)] = inlines.as_slice() else {
                whole.push(self.block(block));
                continue;
            };
            whole.push(self.caption(caption));
            if !attr.identifier.is_empty() {
                whole.push(format!("[#{}]", attr.identifier));
                whole.push(cr());
            }
            whole.push(cat![
                "image::",
                self.image(image_attr, alt, target),
                blankline()
            ]);
        }
        whole
    }

    /// A caption is one line of text, whatever blocks it has.
    fn caption(&mut self, caption: &Caption) -> Doc {
        if caption.long.is_empty() {
            return Doc::default();
        }
        let inlines = crate::wiki::blocks_to_inlines(&caption.long);
        cat![".", self.inlines(&inlines).nowrap(), cr()]
    }

    fn table_caption(&mut self, caption: &Caption) -> Doc {
        if caption.long.is_empty() {
            return Doc::default();
        }
        let inlines = crate::wiki::blocks_to_inlines(&caption.long);
        if inlines.is_empty() {
            return Doc::default();
        }
        // Spaces next to each other are one space, also at the start.
        let is_space = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
        let mut single: Vec<Inline> = Vec::with_capacity(inlines.len());
        for inline in inlines {
            if !(is_space(&inline) && single.last().is_some_and(is_space)) {
                single.push(inline);
            }
        }
        while single.last().is_some_and(is_space) {
            single.pop();
        }
        cat![".", self.inlines(&single).nowrap(), cr()]
    }

    fn table(&mut self, table: &Table) -> Doc {
        let mut whole = Doc::default();
        whole.push(self.table_caption(&table.caption));
        self.table_level += 1;
        whole.push(table_attributes(table));
        whole.push(cr());
        let bar = if self.table_level > 1 { "!" } else { "|" };
        let fence = format!("{bar}===");
        whole.push(fence.as_str());
        whole.push(cr());
        let columns = table.columns.len();
        let head_rows = one_line_row_group(&table.head.rows, columns);
        let foot_rows = one_line_row_group(&table.foot.rows, columns);
        let bodies: Vec<Row> = table
            .bodies
            .iter()
            .flat_map(|body| {
                without_covered_rows(&body.intermediate_head, columns)
                    .into_iter()
                    .chain(without_covered_rows(&body.body_rows, columns))
            })
            .collect();
        let skipped = if has_head(table) { 0 } else { head_rows.len() };
        let feet = if has_contents(&table.foot.rows) {
            foot_rows.len()
        } else {
            0
        };
        let mut rows: Vec<Doc> = head_rows
            .iter()
            .skip(skipped)
            .chain(&bodies)
            .chain(&foot_rows[..feet])
            .map(|row| self.row(row, bar))
            .collect();
        for row in &mut rows {
            if row.is_empty() && !table.columns.is_empty() {
                let mut empty_row = Doc::default();
                for index in 0..table.columns.len() {
                    if index > 0 {
                        empty_row.push(space());
                    }
                    empty_row.push(bar);
                }
                *row = empty_row;
            }
        }
        let limit = wrap_columns(self.options).unwrap_or(100_000);
        let wide = rows.iter().any(|row| row.offset() > limit);
        let head = head_rows.len() - skipped;
        let foot = rows.len() - feet;
        for (index, row) in rows.into_iter().enumerate() {
            if index > head && index < foot && wide {
                whole.push(blankline());
            }
            whole.push(row);
            whole.push(cr());
        }
        whole.push(fence);
        self.table_level -= 1;
        cat![whole, blankline()]
    }

    fn row(&mut self, row: &Row, bar: &str) -> Doc {
        let mut whole = Doc::default();
        for (index, cell) in row.cells.iter().enumerate() {
            if index > 0 {
                whole.push(space());
            }
            match (cell.column_span, cell.row_span) {
                (1, 1) => {}
                (columns, 1) => whole.push(format!("{columns}+")),
                (1, rows) => whole.push(format!(".{rows}+")),
                (columns, rows) => whole.push(format!("{columns}.{rows}+")),
            }
            whole.push(alignment_mark(cell.alignment));
            match cell.blocks.as_slice() {
                [] => whole.push(bar),
                [block @ (Block::Plain(_) | Block::Para(_))] => {
                    whole.push(bar);
                    whole.push(self.block(block).chomp());
                }
                // AsciiDoc tables nest only once.
                _ if self.table_level > 1 => whole.push(bar),
                blocks => {
                    let contents = self.blocks(blocks);
                    whole.push(cat!["a", bar]);
                    if !contents.is_empty() {
                        whole.push(cat![cr(), contents]);
                    }
                }
            }
        }
        whole
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        let outer = self.inside_word;
        let mut whole = Doc::default();
        let mut rest = inlines;
        while let [first, tail @ ..] = rest {
            rest = tail;
            let next_touches = tail
                .first()
                .is_some_and(|next| !is_boundary(next, Edge::Start));
            self.inside_word = next_touches;
            whole.push(self.inline(first));
            if let [next, tail @ ..] = tail
                && (!is_boundary(first, Edge::End)
                    || matches!((first, next), (Inline::Quoted(..), Inline::Span(..))))
            {
                self.inside_word = true;
                whole.push(self.inline(next));
                rest = tail;
            }
        }
        self.inside_word = outer;
        whole
    }

    fn enclosed(&mut self, open: &str, inner: &[Inline], close: &str) -> Doc {
        cat![open, self.inlines(inner), close]
    }

    fn styled(&mut self, open: &str, inner: &[Inline], close: &str) -> Doc {
        let trimmed = trim_inlines(inner);
        let is_blank = |inline: &&Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
        let was_inside_styled = self.inside_styled;
        self.inside_styled = true;
        let mut contents = self.inlines(trimmed);
        self.inside_styled = was_inside_styled;
        // Spaces at the edges stand outside the marks, also those that nested
        // formatting has put outside its own marks. Text that writes nothing
        // has all of them in front.
        let is_space = |node: &&Node| **node == Node::Space;
        let blanks_after = inner.iter().rev().take_while(is_blank).count();
        let mut before = inner.iter().take_while(is_blank).count()
            + contents.nodes().iter().take_while(is_space).count();
        let mut after = blanks_after + contents.nodes().iter().rev().take_while(is_space).count();
        contents.trim_start();
        // Line ends that start the text stay in front of the mark.
        let nodes = contents.nodes_mut();
        if nodes.is_empty() {
            if !trimmed.is_empty() {
                before += blanks_after;
            }
            after = 0;
        }
        let ends = nodes
            .iter()
            .take_while(|node| **node == Node::NewLine)
            .count();
        let mut whole = Doc::default();
        (0..before).for_each(|_| whole.push(space()));
        nodes.drain(..ends).for_each(|node| whole.push(node));
        let broken = contents.ends_line();
        whole.push(cat![open, contents.chomp(), close]);
        if broken {
            whole.push(cr());
        }
        (0..after).for_each(|_| whole.push(space()));
        whole
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(source) => text(&escape(source, self.table_level > 0)),
            Inline::Space => space(),
            Inline::SoftBreak => soft_break(self.options),
            Inline::LineBreak => cat![" +", cr()],
            Inline::Emph(inner) if matches!(inner.as_slice(), [Inline::Strong(_)]) => {
                let [Inline::Strong(inner)] = inner.as_slice() else {
                    return Doc::default();
                };
                self.inline(&Inline::Strong(vec![Inline::Emph(inner.clone())]))
            }
            Inline::Emph(inner) => {
                let mark = if self.inside_word { "__" } else { "_" };
                self.styled(mark, inner, mark)
            }
            Inline::Strong(inner) => {
                let mark = if self.inside_word { "**" } else { "*" };
                self.styled(mark, inner, mark)
            }
            Inline::Strikeout(inner) => self.styled("[line-through]#", inner, "#"),
            Inline::Underline(inner) => self.styled("[.underline]#", inner, "#"),
            Inline::SmallCaps(inner) => self.styled("[smallcaps]#", inner, "#"),
            Inline::Superscript(inner) => self.styled("^", inner, "^"),
            Inline::Subscript(inner) => self.styled("~", inner, "~"),
            Inline::Quoted(kind, inner) => {
                let (open, close) = match (kind, self.legacy) {
                    (QuoteType::SingleQuote, false) => ("'`", "`'"),
                    (QuoteType::DoubleQuote, false) => ("\"`", "`\""),
                    (QuoteType::SingleQuote, true) => ("`", "'"),
                    (QuoteType::DoubleQuote, true) => ("``", "''"),
                };
                self.enclosed(open, inner, close)
            }
            Inline::Code(_, code) => {
                let escaped = if self.legacy {
                    code.replace('`', "\\'")
                } else {
                    escape(code, self.table_level > 0)
                };
                text(&format!("`{escaped}`"))
            }
            Inline::Cite(_, inner) => self.inlines(inner),
            Inline::Math(MathType::InlineMath, source) => {
                self.has_math = true;
                text(&if self.legacy {
                    format!("latexmath:[${source}$]")
                } else {
                    format!("latexmath:[{source}]")
                })
            }
            Inline::Math(MathType::DisplayMath, source) => {
                self.has_math = true;
                let contents = if self.legacy {
                    format!("\\[{source}\\]")
                } else {
                    source.clone()
                };
                let start = if self.inside_styled {
                    Doc::default()
                } else if self.list_level > 0 {
                    cat![cr(), "+", cr()]
                } else {
                    blankline()
                };
                cat![
                    start,
                    "[latexmath]",
                    cr(),
                    "++++",
                    cr(),
                    contents,
                    cr(),
                    "++++",
                    cr(),
                ]
            }
            Inline::RawInline(format, source) => {
                if format.eq_ignore_ascii_case("asciidoc") {
                    text(source)
                } else {
                    Doc::default()
                }
            }
            Inline::Link(_, inner, target) => self.link(inner, target),
            Inline::Image(attr, alt, target) => cat!["image:", self.image(attr, alt, target)],
            Inline::Note(blocks) => match blocks.as_slice() {
                [Block::Plain(inlines) | Block::Para(inlines)] => {
                    self.enclosed("footnote:[", inlines, "]")
                }
                _ => "[multiblock footnote omitted]".into(),
            },
            Inline::Span(attr, inner) => {
                if attr.identifier.is_empty() && attr.classes.is_empty() {
                    return self.inlines(inner);
                }
                let mut names = Vec::new();
                if !attr.identifier.is_empty() {
                    names.push(format!("#{}", attr.identifier));
                }
                names.extend(attr.classes.iter().map(|class| format!(".{class}")));
                let mark = if self.inside_word { "##" } else { "#" };
                let open = if attr.identifier.is_empty() && attr.classes == ["mark"] {
                    mark.to_owned()
                } else {
                    format!("[{}]{mark}", names.join(" "))
                };
                self.enclosed(&open, inner, mark)
            }
        }
    }

    fn link(&mut self, inner: &[Inline], target: &Target) -> Doc {
        let address = target.url.strip_prefix("mailto:").unwrap_or(&target.url);
        if let [Inline::Str(label)] = inner
            && escape_uri(label) == address
        {
            return match address.contains("--") {
                true => text(&format!("link:++{address}++[]")),
                false => text(address),
            };
        }
        let mut label = self.inlines(inner);
        if !matches!(inner, [Inline::Image(..)]) {
            label.replace_in_text(",", "&#44;");
        }
        // Asciidoctor would turn the hyphens into a dash.
        if target.url.contains("--") {
            return cat!["link:++", target.url.as_str(), "++[", label, "]"];
        }
        // Asciidoctor links only these schemes without the macro's name.
        let is_bare = target.url.is_ascii()
            && is_uri(&target.url)
            && ["http:", "https:", "ftp:", "irc:", "mailto:"]
                .iter()
                .any(|scheme| target.url.starts_with(scheme))
            && target.url.matches('#').count() < 2;
        let prefix = if is_bare { "" } else { "link:" };
        cat![prefix, target.url.as_str(), "[", label, "]"]
    }

    /// The target and attribute list shared by block and inline images.
    fn image(&mut self, attr: &Attr, alt: &[Inline], target: &Target) -> Doc {
        // Only a label without any inline is replaced by the name; raw text of
        // another format still counts as a label, though it writes nothing.
        let is_unlabelled = match alt {
            [] => true,
            [Inline::Str(label)] => label.is_empty(),
            _ => false,
        };
        let label = if is_unlabelled {
            text(&escape(stem(&target.url), self.table_level > 0))
        } else {
            self.inlines(alt)
        };
        let mut whole = cat![target.url.as_str(), "[", label];
        if !target.title.is_empty() {
            whole.push(format!(",title=\"{}\"", target.title));
        }
        for name in ["width", "height"] {
            if let Some((_, value)) = attr.key_values.iter().find(|(key, _)| key == name)
                && let Some(size) = crate::layout::blocks::Dimension::parse(value)
            {
                whole.push(match size.percent() {
                    Some(percent) => format!(",scaledwidth={percent:?}%"),
                    None => format!(",{name}={}", size.pixels()),
                });
            }
        }
        whole.push("]");
        whole
    }
}

/// Text that would start an ordered list or a block attribute line.
fn needs_guard(contents: &str) -> bool {
    begins_with_ordered_marker(contents)
        || begins_with_example_marker(contents)
        || (contents.starts_with('[') && contents.ends_with(']'))
}

/// Whether text starts like an example list: `(@)`, `(@label)`, `@)` or `@.`.
fn begins_with_example_marker(contents: &str) -> bool {
    let rest = contents.strip_prefix('(').unwrap_or(contents);
    rest.strip_prefix('@').is_some_and(|rest| {
        rest.trim_start_matches(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
            .strip_prefix([')', '.'])
            .is_some_and(|rest| rest.starts_with(char::is_whitespace))
    })
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Edge {
    Start,
    End,
}

/// Whether formatting next to this edge of the inline is told from a word
/// without doubling its marks.
fn is_boundary(inline: &Inline, edge: Edge) -> bool {
    match inline {
        Inline::Space | Inline::SoftBreak | Inline::LineBreak => true,
        Inline::Str(text) => match edge {
            Edge::Start => text.chars().next(),
            Edge::End => text.chars().next_back(),
        }
        .is_some_and(|ch| ch.is_whitespace() || is_punctuation(ch)),
        Inline::Link(..) | Inline::Image(..) | Inline::Quoted(..) => edge == Edge::End,
        _ => false,
    }
}

/// Spell a leading task box the way Asciidoctor reads it.
fn mark_task(item: &[Block]) -> Vec<Block> {
    let mut item = item.to_vec();
    if let Some(Block::Plain(inlines) | Block::Para(inlines)) = item.first_mut()
        && let Some((done, rest)) = task_item(inlines)
    {
        let mark = if done { "[x]" } else { "[ ]" };
        let mut marked = vec![
            Inline::RawInline("asciidoc".into(), mark.into()),
            Inline::Space,
        ];
        marked.extend(rest.iter().cloned());
        *inlines = marked;
    }
    item
}

fn code_fence(attr: &Attr) -> (Doc, &'static str) {
    if attr.classes.is_empty() {
        return (Doc::default(), "....");
    }
    let numbered = attr.classes.iter().any(|class| class == "numberLines");
    let mut names = vec![if numbered {
        "source%linesnum".to_owned()
    } else {
        "source".to_owned()
    }];
    names.extend(
        attr.classes
            .iter()
            .filter(|class| *class != "numberLines")
            .cloned(),
    );
    (cat![format!("[{}]", names.join(",")), cr()], "----")
}

fn list_attributes(attributes: &ListAttributes) -> Doc {
    let style = match attributes.style {
        ListNumberStyle::DefaultStyle | ListNumberStyle::Example => None,
        ListNumberStyle::Decimal => Some("arabic"),
        ListNumberStyle::LowerRoman => Some("lowerroman"),
        ListNumberStyle::UpperRoman => Some("upperroman"),
        ListNumberStyle::LowerAlpha => Some("loweralpha"),
        ListNumberStyle::UpperAlpha => Some("upperalpha"),
    };
    let mut parts: Vec<String> = style.map(str::to_owned).into_iter().collect();
    if attributes.start != 1 {
        parts.push(format!("start={}", attributes.start));
    }
    if parts.is_empty() {
        Doc::default()
    } else {
        cat![format!("[{}]", parts.join(", ")), cr()]
    }
}

fn alignment_mark(alignment: Alignment) -> &'static str {
    match alignment {
        Alignment::Left => "<",
        Alignment::Center => "^",
        Alignment::Right => ">",
        Alignment::Default => "",
    }
}

/// The rows without those that have no cells because the spans above them
/// fill every column. Those spans get shorter.
fn without_covered_rows(rows: &[Row], columns: usize) -> Vec<Row> {
    let mut kept: Vec<Row> = Vec::with_capacity(rows.len());
    // For each column, the rows its span still covers and the cell it is from.
    let mut spans: Vec<(i64, (usize, usize))> = vec![(0, (0, 0)); columns];
    for row in rows {
        let covered = row.cells.is_empty() && spans.iter().any(|(left, _)| *left > 0);
        if covered {
            let mut shortened = Vec::new();
            for (left, source) in &mut spans {
                if *left > 0 {
                    *left -= 1;
                    if !shortened.contains(source) {
                        shortened.push(*source);
                    }
                }
            }
            for (row, cell) in shortened {
                kept[row].cells[cell].row_span -= 1;
            }
            continue;
        }
        let mut column = 0;
        for (index, cell) in row.cells.iter().enumerate() {
            while column < columns && spans[column].0 > 0 {
                spans[column].0 -= 1;
                column += 1;
            }
            for _ in 0..cell.column_span.max(1) {
                if column < columns {
                    spans[column] = (cell.row_span - 1, (kept.len(), index));
                    column += 1;
                }
            }
        }
        for (left, _) in spans.iter_mut().skip(column) {
            *left = (*left - 1).max(0);
        }
        kept.push(row.clone());
    }
    kept
}

fn has_head(table: &Table) -> bool {
    has_contents(&table.head.rows)
}

/// The AsciiDoc header and footer are one line: a span of the first row of
/// either into the next one goes on there as a blank cell, and a row that has
/// no cells of its own goes away under it.
fn one_line_row_group(rows: &[Row], columns: usize) -> Vec<Row> {
    let mut rows = rows.to_vec();
    if rows.len() < 2 || rows[0].cells.iter().all(|cell| cell.row_span <= 1) {
        return rows;
    }
    let grid = full_rows(columns, &rows[..2]);
    let column_of = |line: usize, cell: &Cell| {
        grid[line]
            .iter()
            .position(|slot| slot.is_some_and(|slot| std::ptr::eq(slot, cell)))
            .unwrap_or(columns)
    };
    let mut second: Vec<(usize, Cell)> = rows[1]
        .cells
        .iter()
        .map(|cell| (column_of(1, cell), cell.clone()))
        .collect();
    let blanks: Vec<(usize, Cell)> = rows[0]
        .cells
        .iter()
        .filter(|cell| cell.row_span > 1)
        .map(|cell| {
            let blank = Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: cell.row_span - 1,
                column_span: cell.column_span,
                blocks: Vec::new(),
            };
            (column_of(0, cell), blank)
        })
        .collect();
    for cell in &mut rows[0].cells {
        cell.row_span = 1;
    }
    if second.is_empty() {
        rows.remove(1);
    } else {
        for (column, blank) in blanks {
            let at = second.iter().position(|(next, _)| *next > column);
            second.insert(at.unwrap_or(second.len()), (column, blank));
        }
        rows[1].cells = second.into_iter().map(|(_, cell)| cell).collect();
    }
    rows
}

fn has_contents(rows: &[Row]) -> bool {
    rows.iter()
        .flat_map(|row| &row.cells)
        .any(|cell| !cell.blocks.is_empty())
}

fn table_attributes(table: &Table) -> Doc {
    let shares: Vec<f64> = table
        .columns
        .iter()
        .map(|column| column.width.unwrap_or(0.0))
        .collect();
    let total: f64 = shares.iter().sum();
    let mut percents: Vec<i64> = shares
        .iter()
        .map(|share| {
            if total > 0.0 {
                (share / total * 100.0).floor() as i64
            } else {
                0
            }
        })
        .collect();
    let missing = 100 - percents.iter().sum::<i64>();
    if total > 0.0 && missing > 0 {
        percents[0] += missing;
    }
    let columns: Vec<String> = table
        .columns
        .iter()
        .zip(percents)
        .map(|(column, percent)| {
            let mark = alignment_mark(column.alignment);
            if percent == 0 {
                mark.to_owned()
            } else {
                format!("{mark}{percent}%")
            }
        })
        .collect();
    let mut line = String::from("[");
    let width = (100.0 * total).floor() as i64;
    if width != 0 {
        line.push_str(&format!("width=\"{width}%\","));
    }
    line.push_str(&format!("cols=\"{}\",", columns.join(",")));
    let mut parts = Vec::new();
    if has_head(table) {
        parts.push("header");
    }
    if has_contents(&table.foot.rows) {
        parts.push("footer");
    }
    if !parts.is_empty() {
        line.push_str(&format!("options=\"{}\",", parts.join(",")));
    }
    line.push(']');
    text(&line)
}

/// Pass runs of markup characters through literally.
fn escape(source: &str, in_table: bool) -> String {
    let mut out = String::with_capacity(source.len());
    let mut literal = false;
    for ch in source.chars() {
        let special = "*_`\\<>#[]{".contains(ch) || (ch == '|' && !in_table);
        if special != literal {
            out.push_str("++");
            literal = special;
        }
        match ch {
            '+' => out.push_str("{plus}"),
            '|' if in_table => out.push_str("{vbar}"),
            _ => out.push(ch),
        }
    }
    if literal {
        out.push_str("++");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_of_markup_characters_share_one_passthrough() {
        assert_eq!(escape("a**b", false), "a++**++b");
        assert_eq!(escape("1+1|2", true), "1{plus}1{vbar}2");
    }

    #[test]
    fn numbered_text_is_kept_from_becoming_a_list() {
        assert!(needs_guard("12. x"));
        assert!(!needs_guard("1.5 x"));
    }
}
