//! Native Texinfo writer.
//!
//! Headings become nodes, and every node lists its children in a menu.

use crate::latex::engine::{attribute, has_class, short_decimal};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::roff::writer::{expand_after_head, expand_spans};
use crate::template;
use crate::tex_layout::{Doc, stack};
use crate::writer::WrapMode;
use folio_core::model::{
    Attr, Block, Caption, Document, Inline, ListAttributes, ListNumberStyle, MetaValue, QuoteType,
    Table,
};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;

pub struct TexinfoWriter;

impl Writer for TexinfoWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut writer = Renderer::new(&document.blocks, options.wrap);
        let mut variables = template::begin(document, options, &mut writer)?;
        // An empty string still counts as a given value.
        let is_given = |name: &str| {
            matches!(document.metadata.get(name), Some(MetaValue::String(_)))
                || !template::line_field(document, name).is_empty()
        };
        let top = if is_given("title") {
            writer.inlines(&template::line_field(document, "title"))
        } else {
            "Top".into()
        };
        let mut body = Doc::from("@node Top\n@top ").then(top).then(Doc::blank());
        body.push(writer.section(&document.blocks, Some(1)));
        if let Some(variables) = &mut variables {
            let has_title_page =
                is_given("title") || is_given("date") || !template::authors(document).is_empty();
            variables.define("titlepage", has_title_page);
            variables.define("strikeout", writer.strikes_out);
        }
        let output = template::finish("texinfo", options, variables, body.into())?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("texinfo", format!("failed writing output: {error}")))
    }
}

struct Node {
    name: String,
}

impl template::FragmentWriter for Renderer {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<crate::layout::Doc, FormatError> {
        Ok(Renderer::inlines(self, inlines).into())
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<crate::layout::Doc, FormatError> {
        // Headings in metadata are no nodes of the document.
        let blocks = blocks
            .iter()
            .map(|block| match block {
                Block::Header(_, _, title) => Block::Plain(title.clone()),
                block => block.clone(),
            })
            .collect::<Vec<_>>();
        Ok(Renderer::blocks(self, &blocks).into())
    }
}

struct Renderer {
    wrap: WrapMode,
    /// All nodes in document order.
    nodes: Vec<Node>,
    next_node: usize,
    by_identifier: BTreeMap<String, usize>,
    /// Commas separate the arguments of links and images.
    in_argument: bool,
    in_node_name: bool,
    in_note: bool,
    in_table_cell: bool,
    /// Whether the macro for deleted text is used.
    strikes_out: bool,
}

/// Headings below this level have no Texinfo counterpart.
const DEEPEST_NODE: i64 = 4;

impl Renderer {
    fn new(blocks: &[Block], wrap: WrapMode) -> Self {
        let mut renderer = Self {
            wrap,
            nodes: Vec::new(),
            next_node: 0,
            by_identifier: BTreeMap::new(),
            in_argument: false,
            in_node_name: false,
            in_note: false,
            in_table_cell: false,
            strikes_out: false,
        };
        let mut headings = Vec::new();
        collect_headings(blocks, &mut headings);
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for (attr, title) in headings {
            let (_, title) = renderer.node_title(title);
            let count = seen.entry(title.clone()).or_default();
            *count += 1;
            let name = if *count == 1 {
                title
            } else {
                format!("{title} {count}")
            };
            if !attr.identifier.is_empty() {
                renderer
                    .by_identifier
                    .insert(attr.identifier.clone(), renderer.nodes.len());
            }
            renderer.nodes.push(Node { name });
        }
        renderer
    }

    /// A title as a menu shows it next to another name, with every space, and
    /// as the name of a node.
    fn node_title(&mut self, title: &[Inline]) -> (String, String) {
        let outer = std::mem::replace(&mut self.in_node_name, true);
        let title = self.inlines(title);
        self.in_node_name = outer;
        let label = title.clone().nowrap_preserving_spaces().render(None);
        (label, crate::layout::Doc::from(title).render(None))
    }

    /// Links to the headings of `level` that come before one above it.
    fn menu(&mut self, level: i64, blocks: &[Block]) -> Doc {
        let mut index = self.next_node;
        let mut lines = Vec::new();
        for block in blocks {
            if let Block::Header(found, _, title) = block {
                if *found < level {
                    break;
                }
                if *found == level && index < self.nodes.len() {
                    // Names were made before links could find their nodes, so
                    // a title with a link can read otherwise here.
                    let (label, short) = self.node_title(title);
                    let name = &self.nodes[index].name;
                    lines.push(Doc::text(&if short == *name {
                        format!("* {name}::")
                    } else {
                        format!("* {label}: {name}.")
                    }));
                }
            }
            index += count_nodes(block);
        }
        if lines.is_empty() {
            return Doc::empty();
        }
        Doc::blank()
            .then("@menu")
            .above(stack(lines))
            .above("@end menu")
    }

    fn blocks(&mut self, blocks: &[Block]) -> Doc {
        self.section(blocks, None)
    }

    /// `pending_menu` is the level of the headings that the open node still
    /// has to list.
    fn section(&mut self, blocks: &[Block], mut pending_menu: Option<i64>) -> Doc {
        let mut result = Doc::empty();
        let mut after_paragraph = false;
        for (index, block) in blocks.iter().enumerate() {
            if let Block::Header(level, _, _) = block {
                if let Some(level) = pending_menu.take() {
                    let menu = self.menu(level, &blocks[index..]);
                    result = result.above(menu);
                }
                if *level < DEEPEST_NODE {
                    pending_menu = Some(level + 1);
                }
            }
            let rendered = self.block(block);
            if matches!(block, Block::Header(..)) {
                after_paragraph = false;
            }
            if rendered.is_empty() {
                continue;
            }
            result = if after_paragraph {
                result.above_blank(rendered)
            } else {
                result.above(rendered)
            };
            after_paragraph = matches!(block, Block::Para(_));
        }
        result
    }

    fn block(&mut self, block: &Block) -> Doc {
        match block {
            Block::Para(inlines) if inlines.is_empty() => empty_example(),
            Block::Para(inlines) if inlines.iter().all(is_code_line) => self.example(inlines),
            Block::Plain(inlines) | Block::Para(inlines) => self.inlines(inlines),
            Block::LineBlock(lines) if lines.is_empty() => empty_example(),
            Block::LineBlock(lines) if lines.iter().flatten().all(is_code_line) => {
                self.example(lines.iter().flatten())
            }
            Block::LineBlock(lines) => self.inlines(&lines.join(&Inline::LineBreak)),
            Block::Header(level, _, title) => self.heading(*level, title),
            Block::CodeBlock(_, text) => {
                let text = text.strip_suffix('\n').unwrap_or(text);
                let lines = text.trim_end_matches('\n');
                Doc::blank()
                    .then("@verbatim")
                    .then(Doc::cr())
                    .then(Doc::text(lines).flush())
                    .then(Doc::text(&text[lines.len()..]))
                    .then(Doc::cr())
                    .then("@end verbatim")
                    .then(Doc::blank())
            }
            Block::RawBlock(format, text) => raw(format, text),
            Block::BlockQuote(children) => Doc::from("@quotation")
                .above(self.blocks(children))
                .above("@end quotation"),
            Block::Div(_, children) => self.blocks(children),
            Block::BulletList(items) => self.list("@itemize", "itemize", items),
            Block::OrderedList(attributes, items) => {
                let start = enumeration_start(*attributes);
                self.list(&format!("@enumerate {start}"), "enumerate", items)
            }
            Block::DefinitionList(items) => {
                let mut result = Doc::from("@table @asis");
                for (term, definitions) in items {
                    let term = self.inlines(term);
                    result = result.above(Doc::from("@item ").then(term));
                    let mut content = Doc::empty();
                    for definition in definitions {
                        let rendered = self.blocks(definition);
                        let ends_loosely = matches!(definition.last(), Some(Block::Para(_)));
                        content = content.above(rendered);
                        if ends_loosely {
                            content.push(Doc::blank());
                        }
                    }
                    if !content.is_empty() {
                        result = result.above_blank(content);
                    }
                }
                result.above("@end table").then(Doc::blank())
            }
            Block::HorizontalRule => Doc::text(&format!(
                "@iftex\n@bigskip@hrule@bigskip\n@end iftex\n@ifnottex\n{}\n@end ifnottex",
                "-".repeat(72)
            ))
            .then(Doc::blank()),
            Block::Figure(_, caption, content) => self.figure(caption, content),
            Block::Table(table) => self.table(table, &table.caption),
        }
    }

    /// Pieces of code and nothing else, each on its own line.
    fn example<'b>(&self, code: impl IntoIterator<Item = &'b Inline>) -> Doc {
        let mut result = Doc::from("@example");
        for inline in code {
            if let Inline::Code(_, text) = inline {
                result = result.above(Doc::text(&self.text(text)));
            }
        }
        result.above("@end example")
    }

    fn heading(&mut self, level: i64, title: &[Inline]) -> Doc {
        if level == 0 {
            let has_title = !title.is_empty();
            let title = self.inlines(title);
            let title = if has_title { title } else { "Top".into() };
            return Doc::from("@node Top\n@top ").then(title).then(Doc::blank());
        }
        if level > DEEPEST_NODE && title.is_empty() {
            return empty_example();
        }
        if !(1..=DEEPEST_NODE).contains(&level) {
            return self.inlines(title);
        }
        let name = self
            .nodes
            .get(self.next_node)
            .map_or_else(String::new, |node| node.name.clone());
        self.next_node += 1;
        let command = match level {
            1 => "@chapter ",
            2 => "@section ",
            3 => "@subsection ",
            _ => "@subsubsection ",
        };
        let title = self.inlines(title);
        Doc::blank()
            .then(Doc::text(&format!("@node {name}")))
            .above(Doc::from(command).then(title))
    }

    fn list(&mut self, open: &str, name: &str, items: &[Vec<Block>]) -> Doc {
        let mut result = Doc::from(open);
        for item in items {
            let mut content = self.blocks(item);
            if matches!(item.last(), Some(Block::Para(_))) {
                content.push(Doc::blank());
            }
            result = result.above("@item").above(content);
        }
        result.above(format!("@end {name}")).then(Doc::blank())
    }

    fn figure(&mut self, caption: &Caption, content: &[Block]) -> Doc {
        if let [Block::Table(table)] = content {
            let caption = if table.caption.long.is_empty() {
                caption
            } else {
                &table.caption
            };
            return self.table(table, caption);
        }
        let content = self.blocks(content);
        let caption = self.caption(caption);
        Doc::from("@float")
            .above(content)
            .above(caption)
            .above("@end float")
    }

    fn caption(&mut self, caption: &Caption) -> Doc {
        let content = self.inlines(&crate::wiki::blocks_to_inlines(&caption.long));
        if content.is_empty() {
            content
        } else {
            content.inside("@caption{", "}")
        }
    }

    fn table(&mut self, table: &Table, caption: &Caption) -> Doc {
        // Spans end with their section of the table.
        let columns = table.columns.len();
        let mut head = expand_spans(&table.head.rows, columns);
        let has_header = head
            .first()
            .is_some_and(|cells| cells.iter().any(|blocks| !blocks.is_empty()));
        head.retain(|cells| cells.iter().any(|blocks| !blocks.is_empty()));
        let mut rows = head;
        rows.extend(expand_after_head(table));
        let mut body = Doc::empty();
        let mut widest = vec![String::new(); table.columns.len()];
        for (index, cells) in rows.iter().enumerate() {
            let is_head = has_header && index == 0;
            body = body.above(if is_head { "@headitem " } else { "@item " });
            let mut row = Doc::empty();
            for (column, blocks) in cells.iter().enumerate() {
                let outer_cell = std::mem::replace(&mut self.in_table_cell, true);
                let first_node = self.next_node;
                // Pandoc concatenates the blocks' layouts, without the
                // separators that `blocks` adds in a cell body.
                let mut sample = Doc::empty();
                for block in blocks.iter() {
                    sample.push(self.block(block));
                }
                let mut sample = sample.render(None);
                // Pandoc's layout ends a document with one newline at most.
                while sample.ends_with("\n\n") {
                    sample.pop();
                }
                self.next_node = first_node;
                let content = self.blocks(blocks);
                self.in_table_cell = outer_cell;
                if let Some(widest) = widest.get_mut(column)
                    && sample.chars().count() >= widest.chars().count()
                {
                    *widest = sample;
                }
                // Leading empty cells are not marked.
                row = if row.is_empty() {
                    content
                } else {
                    row.above(Doc::from(" @tab ").then(content))
                };
            }
            body = body.above(row);
        }
        let has_widths = table
            .columns
            .iter()
            .any(|column| column.width.is_some_and(|width| width > 0.0));
        let spec = if has_widths {
            let fractions: String = table
                .columns
                .iter()
                .map(|column| {
                    let fraction = column.width.unwrap_or(0.0);
                    let rounded = (fraction * 100.0).round_ties_even() / 100.0;
                    format!("{rounded:.2} ")
                })
                .collect();
            format!("@multitable @columnfractions {fractions}")
        } else {
            let samples: String = if rows.is_empty() && table.head.rows.is_empty() {
                String::new()
            } else {
                widest.iter().map(|text| format!("{{{text}}} ")).collect()
            };
            format!("@multitable {samples}")
        };
        let content = Doc::text(&spec).above(body).above("@end multitable");
        let caption = self.caption(caption);
        if caption.is_empty() {
            return content.then(Doc::blank());
        }
        Doc::from("@float Table")
            .above(content)
            .above(caption)
            .above("@end float")
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        let mut result = Doc::empty();
        for inline in inlines {
            result.push(self.inline(inline));
        }
        result
    }

    fn command(&mut self, name: &str, children: &[Inline]) -> Doc {
        self.inlines(children).inside(format!("@{name}{{"), "}")
    }

    fn text(&self, text: &str) -> String {
        let mut escaped = escape(text);
        if self.in_argument {
            escaped = escaped.replace(',', "@comma{}");
        } else if self.in_node_name {
            escaped.retain(|ch| !",:.()".contains(ch));
        }
        escaped
    }

    fn argument(&mut self, inlines: &[Inline]) -> Doc {
        let outer = std::mem::replace(&mut self.in_argument, true);
        let content = self.inlines(inlines);
        self.in_argument = outer;
        content
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(text) => Doc::text_with_noncharacters_zero_width(&self.text(text)),
            Inline::Space => Doc::space(),
            Inline::SoftBreak => match self.wrap {
                WrapMode::Preserve => Doc::cr(),
                WrapMode::Auto | WrapMode::None => Doc::space(),
            },
            Inline::LineBreak => Doc::from("@*").then(Doc::cr()),
            Inline::Emph(children) | Inline::Underline(children) => self.command("emph", children),
            Inline::Strong(children) => self.command("strong", children),
            Inline::Strikeout(children) => {
                self.strikes_out = true;
                self.command("textstrikeout", children)
            }
            Inline::Superscript(children) => self.command("sup", children),
            Inline::Subscript(children) => self.command("sub", children),
            Inline::SmallCaps(children) => self.command("sc", children),
            Inline::Quoted(kind, children) => {
                let (open, close) = match kind {
                    QuoteType::DoubleQuote => ("``", "''"),
                    QuoteType::SingleQuote => ("`", "'"),
                };
                self.inlines(children).inside(open, close)
            }
            Inline::Cite(_, children) | Inline::Span(_, children) => self.inlines(children),
            Inline::Code(attr, text) => {
                let text = self.text(text);
                Doc::text(&if has_class(attr, "variable") {
                    format!("@code{{@var{{{text}}}}}")
                } else {
                    format!("@code{{{text}}}")
                })
            }
            Inline::Math(_, source) => Doc::text(&format!("@math{{{source}}}")),
            Inline::RawInline(format, text) => raw(format, text),
            Inline::Note(content) => {
                let outer_argument = std::mem::replace(&mut self.in_argument, false);
                let outer_note = std::mem::replace(&mut self.in_note, true);
                let content = self.blocks(content);
                self.in_argument = outer_argument;
                self.in_note = outer_note;
                content.inside("@footnote{", "}")
            }
            Inline::Link(_, children, target) => self.link(children, &target.url),
            Inline::Image(attr, alt, target) => self.image(attr, alt, &target.url),
        }
    }

    fn link(&mut self, children: &[Inline], target: &str) -> Doc {
        if let Some(identifier) = target.strip_prefix('#') {
            let name = self
                .by_identifier
                .get(identifier)
                .and_then(|index| self.nodes.get(*index))
                .map_or_else(
                    || {
                        let mut name = escape(target);
                        name.retain(|ch| !",:.()".contains(ch));
                        name
                    },
                    |node| node.name.clone(),
                );
            let content = self.argument(children);
            if matches!(children, [Inline::Str(_)]) && content.render(None) == name {
                return Doc::text(&format!("@ref{{{name}}}"));
            }
            return content.inside(format!("@ref{{{name},,"), "}");
        }
        let address = if self.in_node_name {
            self.text(target)
        } else {
            escape(target)
        };
        // Unescaped braces would end the command early or never.
        if let [Inline::Str(text)] = children
            && !text.contains(['{', '}'])
            && escape_uri(text) == target
        {
            return Doc::text(&format!("@url{{{}}}", escape_uri_target(text)));
        }
        self.argument(children)
            .inside(format!("@uref{{{address},"), "}")
    }

    fn image(&mut self, attr: &Attr, alt: &[Inline], target: &str) -> Doc {
        let decoded = if target.contains(':') {
            target.to_owned()
        } else {
            crate::latex::escape::percent_decode(target)
        };
        let name_start = decoded.rfind('/').map_or(0, |slash| slash + 1);
        let (base, extension) = match decoded[name_start..].rfind('.') {
            Some(dot) => (
                &decoded[..name_start + dot],
                &decoded[name_start + dot + 1..],
            ),
            None => (decoded.as_str(), ""),
        };
        let size = |name: &str| attribute(attr, name).and_then(length).unwrap_or_default();
        let open = format!(
            "@image{{{},{},{},",
            base.replace('@', "@@"),
            size("width"),
            size("height")
        );
        self.argument(alt)
            .inside(open, format!(",{}}}", escape(extension)))
    }
}

fn is_code_line(inline: &Inline) -> bool {
    matches!(inline, Inline::Code(..) | Inline::LineBreak)
}

fn empty_example() -> Doc {
    Doc::from("@example\n@end example")
}

fn raw(format: &str, text: &str) -> Doc {
    match format.to_ascii_lowercase().as_str() {
        "texinfo" => Doc::text(text),
        "latex" | "tex" => Doc::from("@tex\n")
            .then(Doc::text(text))
            .then(Doc::cr())
            .then("@end tex"),
        _ => Doc::empty(),
    }
}

fn block_inlines(block: &Block) -> Vec<&[Inline]> {
    match block {
        Block::Plain(content) | Block::Para(content) | Block::Header(_, _, content) => {
            vec![content]
        }
        Block::LineBlock(lines) => lines.iter().map(Vec::as_slice).collect(),
        Block::DefinitionList(items) => items.iter().map(|(term, _)| term.as_slice()).collect(),
        Block::Table(table) => table.caption.short.iter().map(Vec::as_slice).collect(),
        Block::Figure(_, caption, _) => caption.short.iter().map(Vec::as_slice).collect(),
        _ => Vec::new(),
    }
}

fn collect_inline_headings<'a>(inlines: &'a [Inline], out: &mut Vec<(&'a Attr, &'a [Inline])>) {
    for inline in inlines {
        match inline {
            Inline::Emph(content)
            | Inline::Underline(content)
            | Inline::Strong(content)
            | Inline::Strikeout(content)
            | Inline::Superscript(content)
            | Inline::Subscript(content)
            | Inline::SmallCaps(content)
            | Inline::Quoted(_, content)
            | Inline::Link(_, content, _)
            | Inline::Image(_, content, _)
            | Inline::Span(_, content) => collect_inline_headings(content, out),
            Inline::Cite(citations, content) => {
                for citation in citations {
                    collect_inline_headings(&citation.prefix, out);
                    collect_inline_headings(&citation.suffix, out);
                }
                collect_inline_headings(content, out);
            }
            Inline::Note(blocks) => collect_headings(blocks, out),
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

fn inline_heading_count(inlines: &[Inline]) -> usize {
    inlines
        .iter()
        .map(|inline| match inline {
            Inline::Emph(content)
            | Inline::Underline(content)
            | Inline::Strong(content)
            | Inline::Strikeout(content)
            | Inline::Superscript(content)
            | Inline::Subscript(content)
            | Inline::SmallCaps(content)
            | Inline::Quoted(_, content)
            | Inline::Link(_, content, _)
            | Inline::Image(_, content, _)
            | Inline::Span(_, content) => inline_heading_count(content),
            Inline::Cite(citations, content) => {
                citations
                    .iter()
                    .map(|citation| {
                        inline_heading_count(&citation.prefix)
                            + inline_heading_count(&citation.suffix)
                    })
                    .sum::<usize>()
                    + inline_heading_count(content)
            }
            Inline::Note(blocks) => blocks.iter().map(count_nodes).sum(),
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => 0,
        })
        .sum()
}

fn collect_headings<'a>(blocks: &'a [Block], out: &mut Vec<(&'a Attr, &'a [Inline])>) {
    for block in blocks {
        if let Block::Header(level, attr, title) = block
            && (1..=DEEPEST_NODE).contains(level)
        {
            out.push((attr, title));
        }
        for inlines in block_inlines(block) {
            collect_inline_headings(inlines, out);
        }
        match block {
            Block::Table(table) => collect_headings(&table.caption.long, out),
            Block::Figure(_, caption, _) => collect_headings(&caption.long, out),
            _ => {}
        }
        for children in child_blocks(block) {
            collect_headings(children, out);
        }
    }
}

fn count_nodes(block: &Block) -> usize {
    let own = matches!(block, Block::Header(level, _, _) if (1..=DEEPEST_NODE).contains(level));
    let inline_nodes = block_inlines(block)
        .into_iter()
        .map(inline_heading_count)
        .sum::<usize>();
    let caption_nodes = match block {
        Block::Table(table) => table.caption.long.iter().map(count_nodes).sum(),
        Block::Figure(_, caption, _) => caption.long.iter().map(count_nodes).sum(),
        _ => 0,
    };
    usize::from(own)
        + inline_nodes
        + caption_nodes
        + child_blocks(block)
            .into_iter()
            .flatten()
            .map(count_nodes)
            .sum::<usize>()
}

/// Nested block lists in the order they are written.
fn child_blocks(block: &Block) -> Vec<&[Block]> {
    match block {
        Block::BlockQuote(children) | Block::Div(_, children) | Block::Figure(_, _, children) => {
            vec![children]
        }
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter().map(Vec::as_slice).collect()
        }
        Block::DefinitionList(items) => items
            .iter()
            .flat_map(|(_, definitions)| definitions.iter().map(Vec::as_slice))
            .collect(),
        Block::Table(table) => table
            .head
            .rows
            .iter()
            .chain(
                table
                    .bodies
                    .iter()
                    .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
            )
            .chain(&table.foot.rows)
            .flat_map(|row| row.cells.iter().map(|cell| cell.blocks.as_slice()))
            .collect(),
        _ => Vec::new(),
    }
}

fn enumeration_start(attributes: ListAttributes) -> String {
    let letter = |first: u8| {
        let code = i64::from(first)
            .saturating_add(attributes.start)
            .saturating_sub(1);
        u32::try_from(code)
            .ok()
            .and_then(char::from_u32)
            .filter(|ch| !ch.is_control())
            .map_or_else(String::new, |ch| ch.to_string())
    };
    match attributes.style {
        ListNumberStyle::LowerAlpha => letter(b'a'),
        ListNumberStyle::UpperAlpha => letter(b'A'),
        _ if attributes.start == 1 => String::new(),
        _ => attributes.start.to_string(),
    }
}

fn length(value: &str) -> Option<String> {
    let split = value
        .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(split);
    let number: f64 = number.parse().ok().filter(|number: &f64| *number < 1e6)?;
    match unit.trim() {
        "" | "px" => Some(format!("{}in", short_decimal(number.trunc() / 96.0, 5))),
        "inch" => Some(format!("{}in", short_decimal(number, 5))),
        unit @ ("in" | "cm" | "mm" | "pt" | "pc" | "em") => {
            Some(format!("{}{unit}", short_decimal(number, 5)))
        }
        _ => None,
    }
}

/// The address with the characters that no URI may have percent-encoded.
fn escape_uri(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut buffer = [0; 4];
    for ch in text.chars() {
        if ch.is_whitespace() || "<>|\"{}[]^`".contains(ch) {
            for byte in ch.encode_utf8(&mut buffer).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn escape_uri_target(text: &str) -> String {
    text.split('@').map(escape).collect::<Vec<_>>().join("@")
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '@' => out.push_str("@@"),
            '{' => out.push_str("@{"),
            '}' => out.push_str("@}"),
            '\u{a0}' => out.push_str("@ "),
            '\u{2013}' => out.push_str("--"),
            '\u{2014}' => out.push_str("---"),
            '\u{2019}' => out.push('\''),
            '\u{2026}' => out.push_str("@dots{}"),
            _ => out.push(ch),
        }
    }
    out
}
