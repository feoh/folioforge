//! Native Texinfo writer.
//!
//! Headings become nodes, and every node lists its children in a menu.

use crate::latex::engine::{attribute, has_class, short_decimal};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::roff::writer::expand_spans;
use crate::tex_layout::{Doc, stack};
use crate::writer::WrapMode;
use folio_core::model::{
    Attr, Block, Caption, Document, Inline, ListAttributes, ListNumberStyle, MetaValue, QuoteType,
    Row, Table,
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
        let metadata = |writer: &mut Renderer, name: &str| {
            document
                .metadata
                .get(name)
                .map(|value| writer.metadata(value))
                .unwrap_or_default()
        };
        let title = metadata(&mut writer, "title").join(", ");
        let mut output = String::new();
        if options.standalone {
            output.push_str("\\input texinfo  @c -*-texinfo-*-\n");
            if !title.is_empty() {
                output.push_str(&format!("@settitle {title}\n\n"));
            }
            output.push_str("@documentencoding UTF-8\n");
            if !title.is_empty() {
                output.push_str(&format!(
                    "\n@ifnottex\n@paragraphindent 0\n@end ifnottex\n@titlepage\n@title {title}\n"
                ));
                for author in metadata(&mut writer, "author") {
                    output.push_str(&format!("@author {author}\n"));
                }
                for date in metadata(&mut writer, "date") {
                    output.push_str(&format!("{date}\n"));
                }
                output.push_str("@end titlepage\n");
            }
            output.push('\n');
        }
        let top = if title.is_empty() { "Top" } else { &title };
        let body = Doc::from(format!("@node Top\n@top {top}"))
            .above_blank(writer.section(&document.blocks, Some(1)));
        let width = (options.wrap == WrapMode::Auto).then_some(options.columns);
        output.push_str(&body.render(width));
        output.truncate(output.trim_end_matches('\n').len());
        if document.blocks.is_empty() && !options.standalone {
            output.push('\n');
        }
        if options.standalone {
            output.push_str("\n\n@bye");
        }
        let mut output = options
            .template
            .render(document, &output, "texinfo", options.standalone, |text| {
                escape(text)
            })
            .map_err(|error| FormatError::new("texinfo", error.to_string()))?;
        output.truncate(output.trim_end_matches('\n').len());
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("texinfo", format!("failed writing output: {error}")))
    }
}

struct Node {
    title: String,
    name: String,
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
        };
        let mut headings = Vec::new();
        collect_headings(blocks, &mut headings);
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for (attr, title) in headings {
            renderer.in_node_name = true;
            let title = renderer.inlines(title).render(None);
            renderer.in_node_name = false;
            let count = seen.entry(title.clone()).or_default();
            *count += 1;
            let name = if *count == 1 {
                title.clone()
            } else {
                format!("{title} {count}")
            };
            if !attr.identifier.is_empty() {
                renderer
                    .by_identifier
                    .entry(attr.identifier.clone())
                    .or_insert(renderer.nodes.len());
            }
            renderer.nodes.push(Node { title, name });
        }
        renderer
    }

    fn metadata(&mut self, value: &MetaValue) -> Vec<String> {
        match value {
            MetaValue::String(text) => vec![escape(text)],
            MetaValue::Inlines(inlines) => vec![self.inlines(inlines).render(None)],
            MetaValue::List(values) => values
                .iter()
                .flat_map(|value| self.metadata(value))
                .collect(),
            MetaValue::Bool(_) | MetaValue::Blocks(_) | MetaValue::Map(_) => Vec::new(),
        }
    }

    /// Links to the headings of `level` that come before one above it.
    fn menu(&mut self, level: i64, blocks: &[Block]) -> Doc {
        let mut index = self.next_node;
        let mut lines = Vec::new();
        for block in blocks {
            if let Block::Header(found, _, _) = block {
                if *found < level {
                    break;
                }
                if *found == level
                    && let Some(node) = self.nodes.get(index)
                {
                    lines.push(Doc::text(&if node.name == node.title {
                        format!("* {}::", node.name)
                    } else {
                        format!("* {}: {}.", node.title, node.name)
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
            .then(Doc::blank())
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
            Block::Plain(inlines) | Block::Para(inlines) => self.inlines(inlines),
            Block::LineBlock(lines) if lines.is_empty() => empty_example(),
            Block::LineBlock(lines) => self.inlines(&lines.join(&Inline::LineBreak)),
            Block::Header(level, _, title) => self.heading(*level, title),
            Block::CodeBlock(_, text) => Doc::blank()
                .then("@verbatim")
                .then(Doc::cr())
                .then(Doc::text(text))
                .then(Doc::cr())
                .then("@end verbatim")
                .then(Doc::blank()),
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

    fn heading(&mut self, level: i64, title: &[Inline]) -> Doc {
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
        let mut joined = Vec::new();
        for block in &caption.long {
            let mut inlines = match block {
                Block::Plain(inlines) | Block::Para(inlines) => inlines.clone(),
                Block::CodeBlock(attr, text) => vec![Inline::Code(attr.clone(), text.clone())],
                _ => continue,
            };
            if !joined.is_empty() {
                joined.push(Inline::LineBreak);
            }
            joined.append(&mut inlines);
        }
        if joined.is_empty() {
            Doc::empty()
        } else {
            self.inlines(&joined).inside("@caption{", "}")
        }
    }

    fn table(&mut self, table: &Table, caption: &Caption) -> Doc {
        let has_head = !table.head.rows.is_empty();
        let rows: Vec<Row> = table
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
            .cloned()
            .collect();
        let mut body = Doc::empty();
        let mut widest = vec![String::new(); table.columns.len()];
        for (index, cells) in expand_spans(&rows, table.columns.len()).iter().enumerate() {
            let is_head = has_head && index == 0;
            body = body.above(if is_head { "@headitem " } else { "@item " });
            let mut row = Doc::empty();
            for (column, blocks) in cells.iter().enumerate() {
                let first_node = self.next_node;
                let sample: String = blocks
                    .iter()
                    .map(|block| {
                        let rendered = self.block(block).render(None);
                        rendered.trim_start_matches('\n').replace("\n\n", "\n")
                    })
                    .collect();
                self.next_node = first_node;
                let content = self.blocks(blocks);
                if let Some(widest) = widest.get_mut(column)
                    && crate::layout::width(&sample) >= crate::layout::width(widest)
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
        let has_widths = table.columns.iter().any(|column| column.width.is_some());
        let spec = if has_widths {
            let fractions: String = table
                .columns
                .iter()
                .map(|column| format!("{:.2} ", column.width.unwrap_or(0.0)))
                .collect();
            format!("@multitable @columnfractions {fractions}")
        } else {
            let samples: String = widest.iter().map(|text| format!("{{{text}}} ")).collect();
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
        if self.in_node_name {
            escaped.retain(|ch| !",:.()".contains(ch));
        } else if self.in_argument {
            escaped = escaped.replace(',', "@comma{}");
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
            Inline::Str(text) => Doc::text(&self.text(text)),
            Inline::Space => Doc::space(),
            Inline::SoftBreak => match self.wrap {
                WrapMode::Preserve => Doc::cr(),
                WrapMode::Auto | WrapMode::None => Doc::space(),
            },
            Inline::LineBreak => Doc::from("@*").then(Doc::cr()),
            Inline::Emph(children) | Inline::Underline(children) => self.command("emph", children),
            Inline::Strong(children) => self.command("strong", children),
            Inline::Strikeout(children) => self.command("textstrikeout", children),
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
                let outer = std::mem::replace(&mut self.in_argument, false);
                let content = self.blocks(content);
                self.in_argument = outer;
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
        if let [Inline::Str(text)] = children
            && text == target
            && !text.contains(char::is_whitespace)
        {
            return format!("@url{{{address}}}").into();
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

fn empty_example() -> Doc {
    Doc::from("@example\n@end example").then(Doc::cr())
}

fn raw(format: &str, text: &str) -> Doc {
    match format {
        "texinfo" => Doc::text(text),
        "latex" | "tex" => Doc::from("@tex\n")
            .then(Doc::text(text))
            .then(Doc::cr())
            .then("@end tex"),
        _ => Doc::empty(),
    }
}

fn collect_headings<'a>(blocks: &'a [Block], out: &mut Vec<(&'a Attr, &'a [Inline])>) {
    for block in blocks {
        if let Block::Header(level, attr, title) = block
            && (1..=DEEPEST_NODE).contains(level)
        {
            out.push((attr, title));
        }
        for children in child_blocks(block) {
            collect_headings(children, out);
        }
    }
}

fn count_nodes(block: &Block) -> usize {
    let own = matches!(block, Block::Header(level, _, _) if (1..=DEEPEST_NODE).contains(level));
    usize::from(own)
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
        "" | "px" => Some(format!("{}in", short_decimal(number / 96.0, 5))),
        "inch" => Some(format!("{}in", short_decimal(number, 5))),
        unit @ ("in" | "cm" | "mm" | "pt" | "pc" | "em") => {
            Some(format!("{}{unit}", short_decimal(number, 5)))
        }
        _ => None,
    }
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
