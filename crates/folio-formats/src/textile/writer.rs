//! Native Textile writer.
//!
//! Textile lists and tables hold one line per item, so anything more is
//! written as HTML, inside which paragraphs need tags too.

use crate::extensions::Extensions;
use crate::layout::blocks::{all_rows, body_rows, full_rows, row_sections};
use crate::layout::text;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Document, Inline, ListAttributes, ListNumberStyle,
    QuoteType, Row, Table, Target,
};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;

pub struct TextileWriter;

impl Writer for TextileWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut state = State {
            keeps_tex: Extensions::of_writer("textile", options).has("raw_tex"),
            ..State::default()
        };
        let variables = template::begin(document, options, &mut state)?;
        let mut output = state.blocks(&document.blocks);
        if !state.notes.is_empty() {
            output.push_str("\n\n");
            let notes: Vec<String> = state.notes.into_values().collect();
            output.push_str(&notes.join("\n"));
            output.push('\n');
        }
        if let Some(variables) = variables {
            output = template::fill("textile", options, variables, text(&output))?;
        } else if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("textile", format!("failed writing output: {error}")))
    }
}

template::fragment_writer!(State, text);

#[derive(Default)]
struct State {
    notes: BTreeMap<usize, String>,
    /// The markers of the enclosing simple lists.
    markers: String,
    /// The number the next numbered item has to state.
    start: Option<i64>,
    inside_html: bool,
    /// The `raw_tex` extension.
    keeps_tex: bool,
}

impl State {
    fn keeps_raw(&self, format: &str) -> bool {
        if format.eq_ignore_ascii_case("html") || format.eq_ignore_ascii_case("textile") {
            true
        } else {
            matches!(format, "latex" | "tex") && self.keeps_tex
        }
    }

    fn blocks(&mut self, blocks: &[Block]) -> String {
        self.blocks_with_empty_table_elision(blocks, blocks.len() > 1)
    }

    fn html_container_blocks(&mut self, blocks: &[Block]) -> String {
        self.blocks_with_empty_table_elision(blocks, true)
    }

    fn blocks_with_empty_table_elision(
        &mut self,
        blocks: &[Block],
        elide_empty_tables: bool,
    ) -> String {
        blocks
            .iter()
            .map(|block| match block {
                Block::Table(table) if elide_empty_tables && is_empty_simple_table(table) => {
                    String::new()
                }
                _ => self.block(block),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn paragraph(&self, contents: String) -> String {
        if self.inside_html {
            format!("<p>{contents}</p>")
        } else if self.markers.is_empty() {
            contents + "\n"
        } else {
            contents
        }
    }

    fn block(&mut self, block: &Block) -> String {
        match block {
            Block::Plain(inlines) => self.inlines(inlines),
            Block::Para(inlines) => {
                let contents = self.inlines(inlines);
                self.paragraph(contents)
            }
            Block::LineBlock(lines) => {
                let contents = lines
                    .iter()
                    .map(|line| self.inlines(line))
                    .collect::<Vec<_>>()
                    .join("\n");
                self.paragraph(contents)
            }
            Block::RawBlock(format, source) => {
                if format.eq_ignore_ascii_case("html") || format.eq_ignore_ascii_case("textile") {
                    source.clone()
                } else {
                    String::new()
                }
            }
            Block::HorizontalRule => "<hr />\n".into(),
            Block::Header(level, attr, inlines) => {
                let mut mark = String::new();
                let mut names = attr.classes.join(" ");
                if !attr.identifier.is_empty() {
                    names.push('#');
                    names.push_str(&attr.identifier);
                }
                if !names.is_empty() {
                    mark.push_str(&format!("({names})"));
                }
                if let Some(style) = value(attr, "style") {
                    mark.push_str(&format!("{{{style}}}"));
                }
                if let Some(language) = value(attr, "lang") {
                    mark.push_str(&format!("[{language}]"));
                }
                format!("h{level}{mark}. {}\n", self.inlines(inlines))
            }
            Block::CodeBlock(attr, code) => code_block(attr, code),
            Block::BlockQuote(blocks) => {
                let contents = self.blocks(blocks);
                if matches!(blocks.as_slice(), [Block::Para(_)]) {
                    format!("bq. {contents}\n\n")
                } else {
                    format!("<blockquote>\n\n{contents}\n</blockquote>\n")
                }
            }
            Block::BulletList(items) => self.list(block, items, None),
            Block::OrderedList(attributes, items) => self.list(block, items, Some(attributes)),
            Block::DefinitionList(items) => {
                let outer = std::mem::replace(&mut self.inside_html, true);
                let mut lines = Vec::new();
                for (term, definitions) in items {
                    let label = self.inlines(term);
                    let contents: Vec<String> = definitions
                        .iter()
                        .map(|definition| format!("<dd>{}</dd>", self.blocks(definition)))
                        .collect();
                    lines.push(format!("<dt>{label}</dt>\n{}", contents.join("\n")));
                }
                self.inside_html = outer;
                format!("<dl>\n{}\n</dl>\n", lines.join("\n"))
            }
            Block::Div(attr, blocks) => {
                let contents = self.html_container_blocks(blocks);
                format!("<div{}>\n\n{contents}\n\n</div>\n", html_attributes(attr))
            }
            Block::Figure(attr, caption, content) => self.figure(attr, caption, content),
            Block::Table(table) => self.table(table),
        }
    }

    fn list(
        &mut self,
        block: &Block,
        items: &[Vec<Block>],
        attributes: Option<&ListAttributes>,
    ) -> String {
        if self.inside_html || !is_simple_list(block) {
            let outer = std::mem::replace(&mut self.inside_html, true);
            let lines: Vec<String> = items
                .iter()
                .map(|item| format!("<li>{}</li>", self.blocks(item)))
                .collect();
            self.inside_html = outer;
            let (tag, marks) = match attributes {
                None => ("ul", String::new()),
                Some(attributes) => ("ol", numbering_attributes(attributes)),
            };
            return format!("<{tag}{marks}>\n{}\n</{tag}>\n", lines.join("\n"));
        }
        self.markers
            .push(if attributes.is_some() { '#' } else { '*' });
        let inherited_start = self.start.take();
        self.start = match attributes {
            Some(attributes) => (attributes.start > 1).then_some(attributes.start),
            None => inherited_start,
        };
        let lines: Vec<String> = items
            .iter()
            .map(|item| {
                let contents = self.blocks(item);
                let start = self
                    .start
                    .take()
                    .map_or_else(String::new, |start| start.to_string());
                let marker = format!("{}{start} ", self.markers);
                format!("{marker}{contents}")
            })
            .collect();
        self.start = None;
        self.markers.pop();
        let end = if self.markers.is_empty() { "\n" } else { "" };
        lines.join("\n") + end
    }

    fn figure(&mut self, attr: &Attr, caption: &Caption, content: &[Block]) -> String {
        let caption_inlines = crate::wiki::blocks_to_inlines(&caption.long);
        let label = self.inlines(&caption_inlines);
        let contents = self.html_container_blocks(content);
        let label = if caption_inlines.is_empty() {
            label
        } else {
            format!("<figcaption>\n\n{label}\n\n</figcaption>\n\n")
        };
        format!(
            "<figure{}>\n\n{label}{contents}\n\n</figure>\n",
            html_attributes(attr)
        )
    }

    fn table_caption(&mut self, blocks: &[Block]) -> String {
        self.inlines(&crate::wiki::blocks_to_inlines(blocks))
    }

    fn table(&mut self, table: &Table) -> String {
        if table.columns.is_empty() {
            return self.table_without_columns(table);
        }
        let has_head = table
            .head
            .rows
            .first()
            .is_some_and(|row| row.cells.iter().any(|cell| !cell.blocks.is_empty()));
        let sections = row_sections(table);
        let head_rows = full_rows(table.columns.len(), sections[0].iter());
        let data_rows: Vec<_> = sections[1..]
            .iter()
            .flat_map(|section| full_rows(table.columns.len(), section.iter()))
            .collect();
        let simple = table.caption.long.is_empty()
            && table.columns.iter().all(|column| column.width.is_none());
        if simple {
            return self.simple_table_rows(table, &head_rows, &data_rows, has_head);
        }
        let mut out = String::from("<table>\n");
        if !table.caption.long.is_empty() {
            out.push_str(&format!(
                "<caption>{}</caption>\n",
                self.table_caption(&table.caption.long)
            ));
        }
        if table.columns.iter().any(|column| column.width.is_some()) {
            for column in &table.columns {
                let percent = (100.0 * column.width.unwrap_or(0.0)).floor() as i64;
                out.push_str(&format!("<col width=\"{percent}%\" />\n"));
            }
        }
        let head_body_start = if head_rows.is_empty() { 0 } else { 1 };
        if has_head {
            out.push_str("<thead>\n");
            self.html_grid_rows(table, "th", &head_rows[..1], &mut out);
            out.push_str("</thead>\n");
        }
        out.push_str("<tbody>\n");
        self.html_grid_rows(table, "td", &head_rows[head_body_start..], &mut out);
        self.html_grid_rows(table, "td", &data_rows, &mut out);
        out.push_str("</tbody>\n</table>\n");
        out
    }

    fn table_without_columns(&mut self, table: &Table) -> String {
        let has_head = table
            .head
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .any(|cell| !cell.blocks.is_empty());
        let head: &[Row] = if has_head { &table.head.rows } else { &[] };
        let simple = table.caption.long.is_empty()
            && table.columns.iter().all(|column| column.width.is_none());
        if simple {
            return self.simple_table(table, head);
        }
        let mut out = String::from("<table>\n");
        if !table.caption.long.is_empty() {
            out.push_str(&format!(
                "<caption>{}</caption>\n",
                self.table_caption(&table.caption.long)
            ));
        }
        if has_head {
            out.push_str("<thead>\n");
            self.html_rows(table, "th", head.iter(), &mut out);
            out.push_str("</thead>\n");
        }
        out.push_str("<tbody>\n");
        self.html_rows(
            table,
            "td",
            body_rows(table).chain(&table.foot.rows),
            &mut out,
        );
        out.push_str("</tbody>\n</table>\n");
        out
    }

    fn simple_table_rows(
        &mut self,
        table: &Table,
        head_rows: &[Vec<Option<&Cell>>],
        data_rows: &[Vec<Option<&Cell>>],
        has_head: bool,
    ) -> String {
        let mut rows = Vec::new();
        if has_head {
            rows.push((true, &head_rows[0]));
        }
        let head_body_start = if head_rows.is_empty() { 0 } else { 1 };
        rows.extend(head_rows[head_body_start..].iter().map(|row| (false, row)));
        rows.extend(data_rows.iter().map(|row| (false, row)));
        let mut lines = Vec::new();
        for (heading, row) in rows {
            let mut line = String::from("|");
            for (cell, column) in row.iter().zip(&table.columns) {
                let contents = cell.map_or_else(String::new, |cell| self.blocks(&cell.blocks));
                line.push_str(match column.alignment {
                    _ if heading => "_. ",
                    Alignment::Left => "<. ",
                    Alignment::Right => ">. ",
                    Alignment::Center => "=. ",
                    Alignment::Default => "",
                });
                line.push_str(contents.trim_end_matches('\n'));
                line.push('|');
            }
            lines.push(line);
        }
        lines.join("\n") + "\n"
    }

    fn html_grid_rows(
        &mut self,
        table: &Table,
        tag: &str,
        rows: &[Vec<Option<&Cell>>],
        out: &mut String,
    ) {
        for row in rows {
            out.push_str("<tr>\n");
            for (cell, column) in row.iter().zip(&table.columns) {
                let side = match column.alignment {
                    Alignment::Right => "right",
                    Alignment::Center => "center",
                    Alignment::Left | Alignment::Default => "left",
                };
                let contents = cell.map_or_else(String::new, |cell| self.blocks(&cell.blocks));
                out.push_str(&format!("<{tag} align=\"{side}\">{contents}</{tag}>\n"));
            }
            out.push_str("</tr>\n");
        }
    }

    fn html_rows<'a>(
        &mut self,
        table: &Table,
        tag: &str,
        rows: impl Iterator<Item = &'a Row>,
        out: &mut String,
    ) {
        for row in full_rows(table.columns.len(), rows) {
            out.push_str("<tr>\n");
            for (cell, column) in row.iter().zip(&table.columns) {
                let side = match column.alignment {
                    Alignment::Right => "right",
                    Alignment::Center => "center",
                    Alignment::Left | Alignment::Default => "left",
                };
                let contents = cell.map_or_else(String::new, |cell| self.blocks(&cell.blocks));
                out.push_str(&format!("<{tag} align=\"{side}\">{contents}</{tag}>\n"));
            }
            out.push_str("</tr>\n");
        }
    }

    fn simple_table(&mut self, table: &Table, head: &[Row]) -> String {
        let count = table.columns.len();
        let rows = all_rows(table).skip(table.head.rows.len());
        let mut lines = Vec::new();
        for (heading, rows) in [
            (true, full_rows(count, head)),
            (false, full_rows(count, rows)),
        ] {
            for row in rows {
                let mut line = String::from("|");
                for (cell, column) in row.iter().zip(&table.columns) {
                    let contents = cell.map_or_else(String::new, |cell| self.blocks(&cell.blocks));
                    line.push_str(match column.alignment {
                        _ if heading => "_. ",
                        Alignment::Left => "<. ",
                        Alignment::Right => ">. ",
                        Alignment::Center => "=. ",
                        Alignment::Default => "",
                    });
                    line.push_str(contents.trim_end_matches('\n'));
                    line.push('|');
                }
                lines.push(line);
            }
        }
        lines.join("\n") + "\n"
    }

    fn inlines(&mut self, inlines: &[Inline]) -> String {
        inlines.iter().map(|inline| self.inline(inline)).collect()
    }

    /// A mark that also occurs inside the text would end it early.
    fn styled(&mut self, mark: char, tag: &str, inner: &[Inline]) -> String {
        let contents = self.inlines(inner);
        if contents.contains(mark) {
            return format!("<{tag}>{contents}</{tag}>");
        }
        match mark {
            '^' | '~' => format!("[{mark}{contents}{mark}]"),
            _ => format!("{mark}{contents}{mark}"),
        }
    }

    fn inline(&mut self, inline: &Inline) -> String {
        match inline {
            Inline::Str(source) => escape_text(source),
            Inline::Space | Inline::SoftBreak => " ".into(),
            Inline::LineBreak => "\n".into(),
            Inline::Emph(inner) => self.styled('_', "em", inner),
            Inline::Strong(inner) => self.styled('*', "strong", inner),
            Inline::Underline(inner) => self.styled('+', "u", inner),
            Inline::Strikeout(inner) => self.styled('-', "del", inner),
            Inline::Superscript(inner) => self.styled('^', "sup", inner),
            Inline::Subscript(inner) => self.styled('~', "sub", inner),
            Inline::SmallCaps(inner) | Inline::Span(_, inner) | Inline::Cite(_, inner) => {
                self.inlines(inner)
            }
            Inline::Quoted(QuoteType::SingleQuote, inner) => format!("'{}'", self.inlines(inner)),
            Inline::Quoted(QuoteType::DoubleQuote, inner) => {
                format!("\"{}\"", self.inlines(inner))
            }
            Inline::Code(_, code) => {
                if code.contains('@') {
                    format!("<tt>{}</tt>", escape_html(code))
                } else {
                    format!("@{code}@")
                }
            }
            Inline::Math(_, source) => {
                format!("<span class=\"math\">{}</span>", escape_html(source))
            }
            Inline::RawInline(format, source) => {
                if self.keeps_raw(format) {
                    source.clone()
                } else {
                    String::new()
                }
            }
            Inline::Link(attr, inner, target) => self.link(attr, inner, target),
            Inline::Image(attr, alt, target) => self.image(attr, alt, target),
            Inline::Note(blocks) => {
                // A note inside this one takes the same number and is lost.
                let number = self.notes.len() + 1;
                let contents = self.blocks(blocks);
                self.notes
                    .insert(number, format!("fn{number}. {contents}\n"));
                format!("[{number}]")
            }
        }
    }

    fn link(&mut self, attr: &Attr, inner: &[Inline], target: &Target) -> String {
        if let [Inline::Str(label) | Inline::Code(_, label)] = inner
            && *label == target.url
        {
            let classes = if attr.classes == ["uri"] {
                String::new()
            } else {
                class_mark(attr)
            };
            return format!("\"{classes}$\":{}", target.url);
        }
        let classes = class_mark(attr);
        format!("\"{classes}{}\":{}", self.inlines(inner), target.url)
    }

    fn image(&mut self, attr: &Attr, alt: &[Inline], target: &Target) -> String {
        let label = if target.title.is_empty() {
            self.inlines(alt)
        } else {
            target.title.clone()
        };
        let label = if label.is_empty() {
            label
        } else {
            format!("({label})")
        };
        let classes = class_mark(attr);
        let size = |name: &str| {
            crate::wiki::image_size(attr, name).map(|size| match size {
                crate::wiki::Size::Percent(percent) => format!("{percent:?}%"),
                crate::wiki::Size::Pixels(pixels) => format!("{pixels}px"),
            })
        };
        let style = match (size("width"), size("height")) {
            (None, None) => String::new(),
            (width, height) => format!(
                "{{width:{};height:{};}}",
                width.as_deref().unwrap_or("auto"),
                height.as_deref().unwrap_or("auto")
            ),
        };
        format!("!{classes}{style}{}{label}!", target.url)
    }
}

fn class_mark(attr: &Attr) -> String {
    if attr.classes.is_empty() {
        String::new()
    } else {
        format!("({})", attr.classes.join(" "))
    }
}

fn value<'a>(attr: &'a Attr, name: &str) -> Option<&'a str> {
    attr.key_values
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// Whether every item fits the lines of a Textile list.
fn is_simple_list(block: &Block) -> bool {
    match block {
        Block::BulletList(items) => items.iter().all(|item| is_simple_item(item)),
        Block::OrderedList(attributes, items) => {
            matches!(
                attributes.style,
                ListNumberStyle::DefaultStyle | ListNumberStyle::Decimal
            ) && items.iter().all(|item| is_simple_item(item))
        }
        _ => false,
    }
}

fn is_simple_item(blocks: &[Block]) -> bool {
    match blocks {
        [] | [Block::Plain(_) | Block::Para(_)] => true,
        [list] | [Block::Plain(_) | Block::Para(_), list] => is_simple_list(list),
        _ => false,
    }
}

fn numbering_attributes(attributes: &ListAttributes) -> String {
    let style = match attributes.style {
        ListNumberStyle::DefaultStyle => None,
        ListNumberStyle::Example => Some("example"),
        ListNumberStyle::Decimal => Some("decimal"),
        ListNumberStyle::LowerRoman => Some("lower-roman"),
        ListNumberStyle::UpperRoman => Some("upper-roman"),
        ListNumberStyle::LowerAlpha => Some("lower-alpha"),
        ListNumberStyle::UpperAlpha => Some("upper-alpha"),
    };
    let mut marks = String::new();
    if attributes.start != 1 {
        marks.push_str(&format!(" start=\"{}\"", attributes.start));
    }
    if let Some(style) = style {
        marks.push_str(&format!(" style=\"list-style-type: {style};\""));
    }
    marks
}

/// `bc.` ends at the first blank line, so longer code needs a tag.
fn code_block(attr: &Attr, code: &str) -> String {
    let classes = attr.classes.join(" ");
    let blank = |line: &str| line.chars().all(char::is_whitespace);
    if code.lines().any(blank) {
        let class = if classes.is_empty() {
            classes
        } else {
            format!(" class=\"{}\"", escape_html(&classes))
        };
        return format!("<pre{class}>\n{}\n</pre>\n", escape_html(code));
    }
    let class = if classes.is_empty() {
        classes
    } else {
        format!("({classes})")
    };
    format!("bc{class}. {code}\n\n")
}

/// Attributes of an HTML element; names HTML does not know become data.
fn html_attributes(attr: &Attr) -> String {
    let mut out = String::new();
    if !attr.identifier.is_empty() {
        out.push_str(&format!(" id=\"{}\"", escape_html(&attr.identifier)));
    }
    if !attr.classes.is_empty() {
        out.push_str(&format!(
            " class=\"{}\"",
            escape_html(&attr.classes.join(" "))
        ));
    }
    for (key, value) in &attr.key_values {
        let known = HTML_ATTRIBUTES.contains(&key.as_str())
            || key.starts_with("data-")
            || key.starts_with("aria-")
            || key.contains(':');
        let prefix = if known { "" } else { "data-" };
        out.push_str(&format!(" {prefix}{key}=\"{}\"", escape_html(value)));
    }
    out
}

fn is_empty_simple_table(table: &Table) -> bool {
    let has_head = table
        .head
        .rows
        .first()
        .is_some_and(|row| row.cells.iter().any(|cell| !cell.blocks.is_empty()));
    let head_body_rows = table.head.rows.len().saturating_sub(1);
    table.caption.long.is_empty()
        && table.columns.iter().all(|column| column.width.is_none())
        && !has_head
        && head_body_rows == 0
        && body_rows(table).next().is_none()
        && table.foot.rows.is_empty()
}

/// Attributes Pandoc preserves without a `data-` prefix on block containers.
const HTML_ATTRIBUTES: &[&str] = &[
    "abbr",
    "accesskey",
    "alt",
    "autocapitalize",
    "autofocus",
    "cite",
    "color",
    "cols",
    "colspan",
    "contenteditable",
    "datetime",
    "dir",
    "download",
    "draggable",
    "enterkeyhint",
    "headers",
    "height",
    "hidden",
    "href",
    "hreflang",
    "inert",
    "inputmode",
    "is",
    "itemid",
    "itemprop",
    "itemref",
    "itemscope",
    "itemtype",
    "lang",
    "loading",
    "markdown",
    "media",
    "name",
    "nonce",
    "popover",
    "prefix",
    "rel",
    "role",
    "rows",
    "rowspan",
    "scope",
    "sizes",
    "slot",
    "span",
    "spellcheck",
    "src",
    "srcset",
    "start",
    "style",
    "tabindex",
    "target",
    "title",
    "translate",
    "type",
    "value",
    "vocab",
    "width",
    "wrap",
];

fn escape_html(source: &str) -> String {
    source
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn escape_text(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    for ch in source.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '*' => out.push_str("&#42;"),
            '_' => out.push_str("&#95;"),
            '@' => out.push_str("&#64;"),
            '|' => out.push_str("&#124;"),
            '+' => out.push_str("&#43;"),
            '-' => out.push_str("&#45;"),
            '\u{2019}' => out.push('\''),
            '\u{2026}' => out.push_str("..."),
            '\u{2014}' => out.push_str(" -- "),
            '\u{2013}' => out.push_str(" - "),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_that_mark_text_become_entities() {
        assert_eq!(escape_text("a_b*—"), "a&#95;b&#42; -- ");
    }

    #[test]
    fn a_nested_mark_switches_to_a_tag() {
        let inner = [Inline::Emph(vec![Inline::Str("n".into())])];
        assert_eq!(State::default().styled('_', "em", &inner), "<em>_n_</em>");
    }
}
