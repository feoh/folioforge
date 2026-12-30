//! Native Org mode writer.

use crate::extensions::Extensions;
use crate::layout::Node;
use crate::layout::blocks::{
    body_rows, ends_in_line, escape_uri, is_tight_list, list_markers, soft_break, task_item,
};
use crate::layout::{
    Doc, Justify, after_break, before_non_blank, blankline, cat, cr, fill, hang, hang_after_space,
    nest, prefixed, rect, space, text, vcat, vsep, width,
};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template::{self, TemplateValue};
use crate::tiki::identifiers::haskell_is_space;
use folio_core::model::{
    Attr, Block, Caption, Citation, CitationMode, Document, Inline, ListAttributes,
    ListNumberDelimiter, ListNumberStyle, MathType, QuoteType, Row, Table, Target,
};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;

pub struct OrgWriter;

impl Writer for OrgWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let extensions = Extensions::of_writer("org", options);
        let mut state = State {
            options,
            special_strings: extensions.has("special_strings"),
            smart: extensions.has("smart"),
            smart_quotes: extensions.has("smart_quotes"),
            task_lists: extensions.has("task_lists"),
            citations: extensions.has("citations"),
            notes: Vec::new(),
            has_math: false,
        };
        let mut variables = template::begin(document, options, &mut state)?;
        if let Some(variables) = &mut variables {
            // Org has to be told about markup that it does not expect.
            let mut export = BTreeMap::new();
            if state.smart_quotes {
                export.insert("'".to_owned(), "t".into());
            }
            if !state.special_strings {
                export.insert("-".to_owned(), "nil".into());
            }
            variables.define("options", TemplateValue::Map(export));
        }
        let body = state.blocks(&document.blocks);
        let notes = state.note_definitions();
        if let Some(variables) = &mut variables {
            variables.define("math", state.has_math);
        }
        let output = template::finish("org", options, variables, vsep([body, notes]))?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("org", format!("failed writing output: {error}")))
    }
}

template::fragment_writer!(State<'_>);

struct State<'a> {
    options: &'a FormatOptions,
    special_strings: bool,
    smart: bool,
    smart_quotes: bool,
    has_math: bool,
    task_lists: bool,
    citations: bool,
    notes: Vec<Vec<Block>>,
}

/// Div classes that Org has a block of its own for.
const BLOCK_CLASSES: &[&str] = &[
    "center",
    "quote",
    "warning",
    "note",
    "tip",
    "caution",
    "important",
];

impl State<'_> {
    fn note_definitions(&mut self) -> Doc {
        let mut definitions = Vec::new();
        let mut index = 0;
        while index < self.notes.len() {
            let note = std::mem::take(&mut self.notes[index]);
            index += 1;
            let marker = format!("[fn:{index}] ");
            let contents = self.blocks(&note);
            definitions.push(hang(marker.len(), marker.as_str(), contents));
        }
        vsep(definitions)
    }

    fn blocks(&mut self, blocks: &[Block]) -> Doc {
        vcat(blocks.iter().map(|block| self.block(block)))
    }

    fn block(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) => self.inlines(inlines),
            Block::Para(inlines) => cat![self.inlines(inlines), blankline()],
            Block::LineBlock(lines) => {
                let lines = lines.iter().map(|line| {
                    if line.is_empty() {
                        blankline()
                    } else {
                        self.inlines(line).nowrap()
                    }
                });
                block_of("verse", nest(2, vcat(lines)))
            }
            Block::RawBlock(format, source) => match format.to_lowercase().as_str() {
                "org" | "latex" | "tex" => text(source),
                "html" => cat![
                    blankline(),
                    "#+begin_export html",
                    cr(),
                    nest(2, text(source)),
                    cr(),
                    "#+end_export",
                    blankline(),
                ],
                _ => Doc::default(),
            },
            Block::HorizontalRule => cat![blankline(), "--------------", blankline()],
            Block::Header(level, attr, inlines) => self.header(*level, attr, inlines),
            Block::CodeBlock(attr, code) => code_block(attr, code),
            Block::BlockQuote(blocks) => {
                let contents = self.blocks(blocks).chomp();
                block_of("quote", without_marker_space(contents, blocks))
            }
            Block::BulletList(items) => {
                let contents = items
                    .iter()
                    .map(|item| {
                        let marked = self.task_lists.then(|| mark_task(item));
                        self.item("- ", marked.as_deref().unwrap_or(item))
                    })
                    .collect();
                list(contents, is_tight_list(items))
            }
            Block::OrderedList(attributes, items) => {
                let mut contents = Vec::new();
                for (index, (item, marker)) in items
                    .iter()
                    .zip(markers(*attributes, items.len()))
                    .enumerate()
                {
                    let start = (index == 0 && attributes.start != 1)
                        .then(|| format!("[@{}]", attributes.start));
                    let marked = self.task_lists.then(|| mark_task(item));
                    let item = marked.as_ref().unwrap_or(item);
                    let body = self.item_blocks(item);
                    let is_blank = matches!(item.as_slice(), [Block::Plain(_) | Block::Para(_)])
                        && body.render(None).trim().is_empty();
                    let contents_of_item = match start {
                        // Text that prints nothing takes the space with it.
                        Some(start) if is_blank => cat![marker, space(), start, body],
                        Some(start) if body.is_empty() => {
                            cat![marker, space(), start, last_space()]
                        }
                        Some(start) => {
                            let body = nest(marker.len() + 1, body);
                            cat![marker, space(), start, space(), body]
                        }
                        None if is_blank => hang(marker.len(), marker, body),
                        None if body.is_empty() => cat![marker, last_space()],
                        None => hang_after_space(&marker, body),
                    };
                    contents.push(finish_item(contents_of_item, item));
                }
                list(contents, is_tight_list(items))
            }
            Block::DefinitionList(items) => {
                let mut contents = Vec::new();
                for (term, definitions) in items {
                    let label = self.inlines(term);
                    let mut definition = Vec::new();
                    for blocks in definitions {
                        definition.push(self.blocks(blocks));
                    }
                    contents.push(cat![
                        hang(2, "- ", cat![label, " :: ", vcat(definition)]),
                        if is_tight_list(definitions) {
                            cr()
                        } else {
                            blankline()
                        },
                    ]);
                }
                cat![vcat(contents), blankline()]
            }
            Block::Div(attr, blocks) => self.div(attr, blocks),
            Block::Figure(attr, caption, content) => self.figure(attr, caption, content),
            Block::Table(table) => self.table(table),
        }
    }

    fn item(&mut self, marker: &str, blocks: &[Block]) -> Doc {
        let contents = self.item_blocks(blocks);
        finish_item(hang(marker.len(), marker, contents), blocks)
    }

    /// Everything but text starts on the line after the marker.
    fn item_blocks(&mut self, blocks: &[Block]) -> Doc {
        let contents = self.blocks(blocks);
        match blocks.first() {
            None | Some(Block::Plain(_) | Block::Para(_)) => contents,
            Some(_) => cat![cr(), contents],
        }
    }

    fn header(&mut self, level: i64, attr: &Attr, inlines: &[Inline]) -> Doc {
        let mut tags = Vec::new();
        let mut title = Vec::new();
        let mut title_ended = false;
        for inline in inlines {
            match inline {
                Inline::Span(attr, _) if tag_name(attr).is_some() => {
                    tags.extend(tag_name(attr).map(str::to_owned));
                    title_ended = true;
                }
                other if !title_ended => title.push(other.clone()),
                _ => {}
            }
        }
        let mut title_inlines = title.as_slice();
        while matches!(title_inlines.last(), Some(Inline::Space)) {
            title_inlines = &title_inlines[..title_inlines.len() - 1];
        }
        let mut heading = self.inlines(title_inlines);
        let stars = "*".repeat(usize::try_from(level).unwrap_or(0).min(512));
        if !tags.is_empty() {
            let tags = format!(":{}:", tags.join(":"));
            // The stars count for the first line of the heading only.
            let gap = self
                .options
                .columns
                .saturating_sub(cat![stars.as_str(), " ", heading.clone()].offset() + width(&tags))
                .max(1);
            heading.push(" ".repeat(gap));
            heading.push(tags);
        }
        let mut whole = cat![stars, " ", heading.nowrap(), cr()];
        if *attr != Attr::empty() {
            whole.push(drawer(attr));
            whole.push(cr());
        }
        whole
    }

    fn div(&mut self, attr: &Attr, blocks: &[Block]) -> Doc {
        // Org generates the bibliography from its own citations.
        if self.citations && attr.identifier == "refs" {
            return Doc::default();
        }
        if let Some(cell) = self.notebook_cell(attr, blocks) {
            return cell;
        }
        let block = attr
            .classes
            .iter()
            .position(|class| BLOCK_CLASSES.contains(&class.to_lowercase().as_str()));
        let contents_blocks = if block.is_some()
            && matches!(
                blocks.first(),
                Some(Block::Div(title_attr, _))
                    if title_attr.identifier.is_empty() && title_attr.classes == ["title"]
            ) {
            &blocks[1..]
        } else {
            blocks
        };
        let contents = self.blocks(contents_blocks);
        let is_drawer = attr.classes.iter().any(|class| class == "drawer");
        if let Some(name) = attr.classes.iter().find(|class| *class != "drawer")
            && is_drawer
        {
            let mut lines = vec![text(&format!(":{name}:"))];
            for (key, value) in &attr.key_values {
                lines.push(text(&format!(":{key}: {value}")));
            }
            return cat![
                cr(),
                vcat(lines),
                blankline(),
                contents,
                blankline(),
                ":END:",
                blankline(),
            ];
        }
        let Some(block) = block else {
            let mut whole = blankline();
            if !attr.identifier.is_empty() {
                whole.push(format!("<<{}>>", attr.identifier));
                whole.push(cr());
            }
            whole.push(contents);
            whole.push(blankline());
            return whole;
        };
        let mut whole = blankline();
        if !attr.identifier.is_empty() {
            whole.push(format!("#+name: {}", attr.identifier));
            whole.push(cr());
        }
        let classes = attr
            .classes
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != block)
            .map(|(_, class)| class.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let mut attributes = Vec::new();
        if !classes.is_empty() {
            attributes.push(format!(":class {classes}"));
        }
        for (key, value) in &attr.key_values {
            attributes.push(format!(":{key} {value}"));
        }
        if !attributes.is_empty() {
            whole.push(format!("#+attr_html: {}", attributes.join(" ")));
            whole.push(cr());
        }
        let name = &attr.classes[block];
        cat![
            whole,
            format!("#+begin_{name}"),
            cr(),
            contents.chomp(),
            cr(),
            format!("#+end_{name}"),
            blankline(),
        ]
    }

    /// Jupyter cells and their results, as Emacs' `ob-jupyter` writes them.
    fn notebook_cell(&mut self, attr: &Attr, blocks: &[Block]) -> Option<Doc> {
        match blocks {
            [Block::CodeBlock(code_attr, code), rest @ ..] if attr.classes == ["cell", "code"] => {
                let mut code_attr = code_attr.clone();
                if let Some(language) = code_attr.classes.first_mut() {
                    *language = format!("jupyter-{}", org_language(language));
                }
                let source = code_block(&code_attr, code);
                Some(cat![cr(), source, self.blocks(rest)])
            }
            [Block::CodeBlock(_, code)] if attr.classes == ["output", "execute_result"] => {
                let lines = code.trim_end_matches('\n');
                Some(cat![cr(), "#+RESULTS:", cr(), prefixed(": ", text(lines)),])
            }
            _ => None,
        }
    }

    fn figure(&mut self, attr: &Attr, caption: &Caption, content: &[Block]) -> Doc {
        let mut whole = Doc::default();
        if !caption.long.is_empty() {
            whole.push(self.caption(&caption.long));
            whole.push(cr());
        }
        if !attr.identifier.is_empty() {
            whole.push(format!("<<{}>>", attr.identifier));
            whole.push(cr());
        }
        cat![whole, self.blocks(content), blankline()]
    }

    fn caption(&mut self, blocks: &[Block]) -> Doc {
        cat![
            "#+caption: ",
            self.inlines(&crate::wiki::blocks_to_inlines(blocks))
        ]
    }

    fn table_caption(&mut self, blocks: &[Block]) -> Option<Doc> {
        let inlines = crate::wiki::blocks_to_inlines(blocks);
        if inlines.is_empty() {
            None
        } else {
            Some(cat!["#+caption: ", self.inlines(&inlines)])
        }
    }

    fn table(&mut self, table: &Table) -> Doc {
        if table.columns.is_empty() {
            let rows = body_rows(table)
                .chain(&table.foot.rows)
                .map(|_| text("|  |"));
            let mut whole = vcat(rows);
            if let Some(caption) = self.table_caption(&table.caption.long) {
                whole.push(cr());
                whole.push(caption);
            }
            return cat![whole, blankline()];
        }
        let caption = self.table_caption(&table.caption.long);
        let head_rows = table.head.rows.as_slice();
        let mut head = self.rows(table, head_rows);
        let empty_first_head = head_rows
            .first()
            .is_some_and(|row| row.cells.iter().all(|cell| cell.blocks.is_empty()));
        if empty_first_head && !head.is_empty() {
            head.remove(0);
        }
        let mut body = Vec::new();
        for part in &table.bodies {
            body.extend(self.rows(table, &part.intermediate_head));
            body.extend(self.rows(table, &part.body_rows));
        }
        body.extend(self.rows(table, &table.foot.rows));
        let widths: Vec<usize> = (0..table.columns.len())
            .map(|column| {
                head.iter()
                    .chain(&body)
                    .map(|row| row[column].offset())
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let row_line = |row: &Vec<Doc>| {
            let mut line = cat![fill("| ")];
            for (index, (cell, size)) in row.iter().zip(&widths).enumerate() {
                if index > 0 {
                    line.push(fill(" | "));
                }
                line.push(rect(Justify::Left, *size, cell));
            }
            line.push(fill(" |"));
            line
        };
        let rule = widths
            .iter()
            .map(|size| "-".repeat(size + 2))
            .collect::<Vec<_>>()
            .join("+");
        let mut lines = Vec::new();
        for (index, row) in head.iter().enumerate() {
            lines.push(row_line(row));
            if index == 0 && !empty_first_head {
                lines.push(text(&format!("|{rule}|")));
            }
        }
        lines.extend(body.iter().map(row_line));
        let mut whole = vcat(lines);
        if let Some(caption) = caption {
            whole.push(cr());
            whole.push(caption);
        }
        cat![whole, blankline()]
    }

    /// The rows with an empty cell wherever a span covers the grid.
    fn rows(&mut self, table: &Table, rows: &[Row]) -> Vec<Vec<Doc>> {
        let count = table.columns.len();
        let mut covered = vec![0_i64; count];
        let mut result = Vec::new();
        for row in rows {
            let mut line = vec![Doc::default(); count];
            let mut column = 0;
            for cell in &row.cells {
                while column < count && covered[column] > 0 {
                    column += 1;
                }
                if column >= count {
                    break;
                }
                line[column] = self.blocks(&cell.blocks);
                let span = usize::try_from(cell.column_span).unwrap_or(1).max(1);
                let end = column.saturating_add(span).min(count);
                covered[column..end].fill(cell.row_span.max(1));
                column = end;
            }
            for remaining in &mut covered {
                *remaining = (*remaining - 1).max(0);
            }
            result.push(line);
        }
        result
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        let mut whole = Doc::default();
        for (index, inline) in inlines.iter().enumerate() {
            // No line may break before a note, or before text that would start
            // a list there.
            let keeps_line = match inlines.get(index + 1) {
                Some(Inline::Note(_)) => true,
                Some(Inline::Str(text)) => is_list_marker(text),
                _ => false,
            };
            if keeps_line && matches!(inline, Inline::Space | Inline::SoftBreak) {
                whole.push(" ");
            } else {
                whole.push(self.inline(inline));
            }
        }
        whole
    }

    fn enclosed(&mut self, open: &str, inner: &[Inline], close: &str) -> Doc {
        cat![open, self.inlines(inner), close]
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(source) => {
                let mut whole = Doc::default();
                if source.starts_with(['#', '*', '|']) {
                    whole.push(after_break("\u{200b}"));
                }
                whole.push(self.plain_text(source));
                whole
            }
            Inline::Space => space(),
            Inline::SoftBreak => soft_break(self.options),
            Inline::LineBreak => cat!["\\\\", cr()],
            Inline::Emph(inner) => self.enclosed("/", inner, "/"),
            Inline::Strong(inner) => self.enclosed("*", inner, "*"),
            Inline::Underline(inner) => self.enclosed("_", inner, "_"),
            Inline::Strikeout(inner) => self.enclosed("+", inner, "+"),
            Inline::Superscript(inner) => self.enclosed("^{", inner, "}"),
            Inline::Subscript(inner) => self.enclosed("_{", inner, "}"),
            Inline::SmallCaps(inner) => self.inlines(inner),
            Inline::Quoted(kind, inner) => {
                let plain = self.smart || self.smart_quotes;
                let (open, close) = match (kind, plain) {
                    (QuoteType::SingleQuote, true) => ("'", "'"),
                    (QuoteType::DoubleQuote, true) => ("\"", "\""),
                    (QuoteType::SingleQuote, false) => ("‘", "’"),
                    (QuoteType::DoubleQuote, false) => ("“", "”"),
                };
                self.enclosed(open, inner, close)
            }
            Inline::Cite(citations, inner) => {
                if self.citations {
                    self.citation(citations)
                } else {
                    self.inlines(inner)
                }
            }
            Inline::Code(_, code) => {
                let mark = if code.contains('=') { '~' } else { '=' };
                text(&format!("{mark}{code}{mark}"))
            }
            Inline::Math(..) if !self.has_math => {
                self.has_math = true;
                self.inline(inline)
            }
            Inline::Math(MathType::InlineMath, source) => text(&format!("\\({source}\\)")),
            Inline::Math(MathType::DisplayMath, source) => text(&format!("\\[{source}\\]")),
            Inline::RawInline(format, source) => match format.to_lowercase().as_str() {
                "latex" | "tex" if source.starts_with("\\begin") => cat![cr(), text(source), cr()],
                "org" | "latex" | "tex" => text(source),
                _ => Doc::default(),
            },
            Inline::Link(_, inner, target) => self.link(inner, target),
            Inline::Image(_, _, target) => text(&format!("[[{}]]", org_path(&target.url))),
            Inline::Note(blocks) => {
                self.notes.push(blocks.clone());
                text(&format!("[fn:{}]", self.notes.len()))
            }
            Inline::Span(attr, inner) => {
                if inner.is_empty()
                    && !attr.identifier.is_empty()
                    && attr.classes.is_empty()
                    && attr.key_values.is_empty()
                {
                    text(&format!("<<{}>>", attr.identifier))
                } else {
                    self.inlines(inner)
                }
            }
        }
    }

    fn plain_text(&self, source: &str) -> String {
        let mut out = String::with_capacity(source.len());
        for ch in source.chars() {
            match ch {
                '\u{2026}' if self.special_strings || self.smart => out.push_str("..."),
                '\u{2014}' if self.special_strings || self.smart => out.push_str("---"),
                '\u{2013}' if self.special_strings || self.smart => out.push_str("--"),
                '\u{ad}' if self.special_strings => out.push_str("\\-"),
                '\u{2019}' if self.special_strings || self.smart => out.push('\''),
                _ => out.push(ch),
            }
        }
        out
    }

    fn link(&mut self, inner: &[Inline], target: &Target) -> Doc {
        if let [Inline::Str(label)] = inner
            && escape_uri(label) == target.url
        {
            return text(&format!("[[{}]]", org_path(label)));
        }
        let label = self
            .inlines(inner)
            .nowrap()
            .render(None)
            .replace("]]", "]\u{200b}]");
        let label = match label.strip_suffix(']') {
            Some(start) => format!("{start}\u{200b}]"),
            None => label,
        };
        text(&format!("[[{}][{label}]]", org_path(&target.url)))
    }

    fn citation(&mut self, citations: &[Citation]) -> Doc {
        let style = match citations {
            [first, ..] if first.mode == CitationMode::AuthorInText => "/t",
            // The style would hide the authors of the other works too.
            [only] if only.mode == CitationMode::SuppressAuthor => "/na",
            _ => "",
        };
        let mut whole = text(&format!("[cite{style}:"));
        for (index, citation) in citations.iter().enumerate() {
            if index > 0 {
                whole.push("; ");
            }
            let is_empty = |inline: &Inline| matches!(inline, Inline::Str(text) if text.is_empty());
            if !citation.prefix.iter().all(is_empty) {
                let mut prefix = self.inlines(&citation.prefix);
                prefix.replace_in_text("\u{a0}", " ");
                whole.push(prefix);
                whole.push(space());
            }
            whole.push(format!("@{}", citation.id));
            let suffix = match crate::csl::org_locator(&citation.suffix) {
                Some((locator, rest)) => {
                    if !locator.is_empty() {
                        whole.push(space());
                        whole.push(locator);
                    }
                    rest
                }
                None => {
                    let mut suffix = citation.suffix.clone();
                    let is_joined = match suffix.first() {
                        Some(Inline::Space) | None => true,
                        Some(Inline::Str(text)) => {
                            text.starts_with(|ch: char| ch.is_ascii_punctuation() || !ch.is_ascii())
                        }
                        Some(_) => false,
                    };
                    if !is_joined {
                        suffix.splice(..0, [Inline::Str(",".into()), Inline::Space]);
                    }
                    suffix
                }
            };
            if !suffix.is_empty() {
                whole.push(space());
                whole.push(self.inlines(&suffix));
            }
        }
        whole.push("]");
        whole
    }
}

/// Org numbers lists with digits only.
fn markers(attributes: ListAttributes, count: usize) -> Vec<String> {
    let delimiter = match attributes.delimiter {
        ListNumberDelimiter::OneParen | ListNumberDelimiter::TwoParens => {
            ListNumberDelimiter::OneParen
        }
        _ => ListNumberDelimiter::Period,
    };
    list_markers(
        ListAttributes {
            start: attributes.start,
            style: ListNumberStyle::Decimal,
            delimiter,
        },
        count,
    )
}

fn tag_name(attr: &Attr) -> Option<&str> {
    attr.key_values
        .iter()
        .find(|(key, _)| key == "tag-name")
        .map(|(_, value)| value.as_str())
}

fn drawer(attr: &Attr) -> Doc {
    let mut lines = vec![text(":PROPERTIES:")];
    if !attr.identifier.is_empty() {
        lines.push(text(&format!(":CUSTOM_ID: {}", attr.identifier)));
    }
    if !attr.classes.is_empty() {
        lines.push(text(&format!(":CLASS: {}", attr.classes.join(" "))));
    }
    for (key, value) in &attr.key_values {
        lines.push(text(&format!(":{key}: {value}")));
    }
    lines.push(text(":END:"));
    vcat(lines)
}

fn is_list_marker(text: &str) -> bool {
    text == "-"
        || text.strip_suffix(['.', ')']).is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// The space after a marker without text. A line that has no room for it breaks
/// there, which leaves no space behind.
fn last_space() -> Doc {
    // A space with nothing at all after it would not be written.
    cat![space(), before_non_blank(Doc::default())]
}

/// An empty ordered item that ends what encloses its list loses the space
/// after its marker.
fn without_marker_space(mut contents: Doc, blocks: &[Block]) -> Doc {
    fn ends_in_marker(blocks: &[Block]) -> bool {
        match blocks.last() {
            Some(Block::OrderedList(_, items)) => items
                .last()
                .is_some_and(|item| item.is_empty() || ends_in_marker(item)),
            Some(Block::BulletList(items)) => items.last().is_some_and(|item| ends_in_marker(item)),
            Some(Block::DefinitionList(items)) => items
                .last()
                .and_then(|(_, definitions)| definitions.last())
                .is_some_and(|definition| ends_in_marker(definition)),
            Some(Block::Div(_, inner)) => ends_in_marker(inner),
            _ => false,
        }
    }
    fn trim(doc: &mut Doc) {
        while let Some(node) = doc.nodes_mut().last_mut() {
            match node {
                Node::Text(text) => {
                    text.truncate(text.trim_end_matches(' ').len());
                    return;
                }
                Node::Prefixed(_, inner) => return trim(inner),
                Node::Cr
                | Node::NewLine
                | Node::Blank(_)
                | Node::Space
                | Node::BeforeNonBlank(_) => {
                    doc.nodes_mut().pop();
                }
                _ => return,
            }
        }
    }
    if ends_in_marker(blocks) {
        trim(&mut contents);
    }
    contents
}

fn finish_item(contents: Doc, blocks: &[Block]) -> Doc {
    let contents = without_marker_space(contents, blocks);
    if blocks.is_empty() || ends_in_line(blocks) || ends_in_definition_list(blocks) {
        cat![contents.chomp(), cr()]
    } else {
        cat![contents.chomp(), blankline()]
    }
}

fn ends_in_definition_list(blocks: &[Block]) -> bool {
    matches!(blocks.first(), Some(Block::Plain(_) | Block::Para(_)))
        && ends_in_plain_definition_list(blocks)
}

fn ends_in_plain_definition_list(blocks: &[Block]) -> bool {
    match blocks.last() {
        Some(Block::DefinitionList(items)) => items.last().is_some_and(|(_, definitions)| {
            definitions
                .last()
                .is_some_and(|definition| matches!(definition.last(), Some(Block::Plain(_))))
        }),
        Some(Block::BulletList(items) | Block::OrderedList(_, items)) => items
            .last()
            .is_some_and(|item| ends_in_plain_definition_list(item)),
        _ => false,
    }
}

fn list(items: Vec<Doc>, tight: bool) -> Doc {
    let contents = if tight { vcat(items) } else { vsep(items) };
    cat![contents, blankline()]
}

fn mark_task(item: &[Block]) -> Vec<Block> {
    let mut item = item.to_vec();
    if let Some(Block::Plain(inlines) | Block::Para(inlines)) = item.first_mut()
        && let Some((done, rest)) = task_item(inlines)
    {
        let mark = if done { "[X]" } else { "[ ]" };
        let mut marked = vec![Inline::RawInline("org".into(), mark.into()), Inline::Space];
        marked.extend(rest.iter().cloned());
        *inlines = marked;
    }
    item
}

fn block_of(name: &str, contents: Doc) -> Doc {
    cat![
        blankline(),
        format!("#+begin_{name}"),
        cr(),
        contents.chomp(),
        cr(),
        format!("#+end_{name}"),
        blankline(),
    ]
}

/// Lines that Org would read as headings or keywords are quoted by commas.
fn quote_code(code: &str) -> String {
    code.split('\n')
        .map(|line| {
            let bare = line.trim_start_matches(haskell_is_space);
            let commas = bare.trim_start_matches(',');
            if commas.starts_with('*') || commas.starts_with("#+") {
                format!("{},{bare}", &line[..line.len() - bare.len()])
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn org_language(class: &str) -> &str {
    match class {
        "c" => "C",
        "commonlisp" => "lisp",
        "r" => "R",
        "bash" => "sh",
        _ => class,
    }
}

fn code_block(attr: &Attr, code: &str) -> Doc {
    let mut whole = Doc::default();
    if !attr.identifier.is_empty() {
        whole.push(format!("#+name: {}", attr.identifier));
        whole.push(cr());
    }
    let language = match attr.classes.first().map(String::as_str) {
        None | Some("example") => None,
        Some("code") => attr
            .classes
            .get(1)
            .map(|language| format!("jupyter-{}", org_language(language))),
        Some(language) => Some(org_language(language).to_owned()),
    };
    let (open, close) = match language {
        None => ("#+begin_example".to_owned(), "#+end_example"),
        Some(language) => {
            let mut line = format!("#+begin_src {language}");
            if attr.classes.iter().any(|class| class == "numberLines") {
                line.push_str(" -n");
                if let Some((_, start)) = attr.key_values.iter().find(|(key, _)| key == "startFrom")
                {
                    line.push_str(&format!(" {}", start.trim_end()));
                }
            }
            for (key, value) in &attr.key_values {
                if key != "startFrom" && key != "org-language" {
                    line.push_str(&format!(" :{key} {value}"));
                }
            }
            (line, "#+end_src")
        }
    };
    cat![
        whole,
        open,
        cr(),
        text(&quote_code(code)),
        cr(),
        close,
        blankline()
    ]
}

/// Targets that are neither addresses nor paths by themselves name files.
fn org_path(target: &str) -> String {
    let scheme = target.split_once(':').is_some_and(|(scheme, _)| {
        scheme
            .chars()
            .all(|ch| ch.is_alphanumeric() || "+-.".contains(ch))
    });
    let known = target.is_empty()
        || scheme
        || ["#", "/", "./", "../"]
            .iter()
            .any(|start| target.starts_with(start));
    let mut path = if known {
        String::new()
    } else {
        "file:".to_owned()
    };
    let mut chars = target.chars().peekable();
    while let Some(ch) = chars.next() {
        if matches!(ch, '[' | ']') || (ch == '\\' && chars.peek().is_none()) {
            path.push('\\');
        }
        path.push(ch);
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_targets_are_files() {
        assert_eq!(org_path("a/b.png"), "file:a/b.png");
        assert_eq!(org_path("#top"), "#top");
        assert_eq!(org_path("http://a.b/[c]"), "http://a.b/\\[c\\]");
    }

    #[test]
    fn code_lines_that_look_like_syntax_are_quoted() {
        assert_eq!(quote_code("* a\n#x\n ,#+b"), ",* a\n#x\n ,,#+b");
    }
}
