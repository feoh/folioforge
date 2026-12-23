//! TEI Simple output writer.

use crate::registry::{ArtifactSink, FormatError, FormatOptions, TopLevelDivision, Writer};
use folio_core::model::{Block, Document, Inline, ListNumberStyle, MetaValue, Row, Target};
use folio_core::resource::ConversionContext;

const NS: &str = "http://www.tei-c.org/ns/1.0";

struct Tei {
    out: String,
    indent: usize,
}

impl Tei {
    fn text(&mut self, text: &str) {
        escape(text, &mut self.out);
    }

    fn attr(&mut self, name: &str, value: &str) {
        self.out.push(' ');
        self.out.push_str(name);
        self.out.push_str("=\"");
        escape_attr(value, &mut self.out);
        self.out.push('\"');
    }

    fn line(&mut self, markup: &str) {
        self.out.push_str(&" ".repeat(self.indent));
        self.out.push_str(markup);
        self.out.push('\n');
    }

    fn open(&mut self, markup: &str) {
        self.line(markup);
        self.indent += 2;
    }

    fn close(&mut self, tag: &str) {
        self.indent -= 2;
        self.line(&format!("</{tag}>"));
    }

    fn inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            match inline {
                Inline::Str(s) => self.text(s),
                Inline::Space | Inline::SoftBreak => self.out.push(' '),
                Inline::LineBreak => self.out.push_str("<lb />"),
                Inline::Emph(xs) => self.rendition("italic", xs),
                Inline::Underline(xs) => self.rendition("underline", xs),
                Inline::Strong(xs) => self.rendition("bold", xs),
                Inline::Strikeout(xs) => self.rendition("strikethrough", xs),
                Inline::Superscript(xs) => self.rendition("superscript", xs),
                Inline::Subscript(xs) => self.rendition("subscript", xs),
                Inline::SmallCaps(xs) => self.rendition("smallcaps", xs),
                Inline::Quoted(_, xs) => self.wrap_inline("quote", xs),
                Inline::Code(_, s) => {
                    self.out.push_str("<seg type=\"code\">");
                    self.text(s);
                    self.out.push_str("</seg>");
                }
                Inline::Math(_, s) => {
                    self.out.push_str("<formula notation=\"TeX\">");
                    self.text(s);
                    self.out.push_str("</formula>");
                }
                Inline::Link(_, xs, target) => {
                    self.out.push_str("<ref target=\"");
                    escape_attr(&target.url, &mut self.out);
                    self.out.push_str("\">");
                    self.inlines(xs);
                    self.out.push_str("</ref>");
                }
                Inline::Image(attr, xs, target) => self.image(&attr.identifier, xs, target),
                Inline::Note(blocks) => {
                    self.out.push_str("<note>\n");
                    self.indent += 2;
                    self.blocks(blocks);
                    self.indent -= 2;
                    self.out.push_str(&" ".repeat(self.indent));
                    self.out.push_str("</note>");
                }
                Inline::Span(_, xs) | Inline::Cite(_, xs) => self.inlines(xs),
                Inline::RawInline(format, value) if format == "tei" => self.out.push_str(value),
                Inline::RawInline(_, _) => {}
            }
        }
    }

    fn image(&mut self, identifier: &str, alternate: &[Inline], target: &Target) {
        let indent = " ".repeat(self.indent);
        self.out.push_str(&format!("<figure>\n{indent}  <head>"));
        self.inlines(alternate);
        self.out
            .push_str(&format!("</head>\n{indent}  <graphic url=\""));
        escape_attr(&target.url, &mut self.out);
        self.out.push('"');
        if !identifier.is_empty() {
            self.attr("xml:id", identifier);
        }
        self.out.push_str(" />\n");
        if !target.title.is_empty() {
            self.out.push_str(&format!("{indent}  <figDesc>"));
            self.text(&target.title);
            self.out.push_str("</figDesc>\n");
        }
        self.out.push_str(&format!("{indent}</figure>"));
    }

    fn rendition(&mut self, name: &str, children: &[Inline]) {
        self.wrap_inline(&format!("hi rendition=\"simple:{name}\""), children);
    }

    fn wrap_inline(&mut self, element: &str, children: &[Inline]) {
        self.out.push('<');
        self.out.push_str(element);
        self.out.push('>');
        self.inlines(children);
        let tag = element.split_whitespace().next().unwrap_or(element);
        self.out.push_str("</");
        self.out.push_str(tag);
        self.out.push('>');
    }

    fn paragraph(&mut self, identifier: &str, inlines: &[Inline]) {
        self.out.push_str(&" ".repeat(self.indent));
        self.out.push_str("<p");
        if !identifier.is_empty() {
            self.attr("xml:id", identifier);
        }
        self.out.push('>');
        self.inlines(inlines);
        self.out.push_str("</p>\n");
    }

    /// A section needs content, so one without any gets an empty paragraph.
    fn close_section(&mut self) {
        if self.out.ends_with("</head>\n") {
            self.line("<p></p>");
        }
        self.close("div");
    }

    fn blocks(&mut self, blocks: &[Block]) {
        let mut sections: Vec<i64> = Vec::new();
        self.blocks_in(blocks, &mut sections);
        for _ in sections {
            self.close_section();
        }
    }

    fn blocks_in(&mut self, blocks: &[Block], sections: &mut Vec<i64>) {
        for block in blocks {
            match block {
                Block::Plain(xs) | Block::Para(xs) => self.paragraph("", xs),
                Block::Header(level, attr, xs) => {
                    let level = *level;
                    while sections.last().is_some_and(|open| *open >= level) {
                        self.close_section();
                        sections.pop();
                    }
                    sections.push(level);
                    let kind = match level {
                        ..=-1 => "part".to_owned(),
                        0 => "chapter".to_owned(),
                        1..=5 => format!("level{level}"),
                        _ => "section".to_owned(),
                    };
                    self.out.push_str(&" ".repeat(self.indent));
                    self.out.push_str("<div");
                    self.attr("type", &kind);
                    if !attr.identifier.is_empty() {
                        self.attr("xml:id", &attr.identifier);
                    }
                    self.out.push_str(">\n");
                    self.indent += 2;
                    self.out.push_str(&" ".repeat(self.indent));
                    self.wrap_inline("head", xs);
                    self.out.push('\n');
                }
                // TEI output has no generic container; only a lone paragraph
                // can carry the identifier.
                Block::Div(attr, xs) => match xs.as_slice() {
                    [Block::Plain(inlines) | Block::Para(inlines)] => {
                        self.paragraph(&attr.identifier, inlines);
                    }
                    _ => {
                        let outer = sections.len();
                        self.blocks_in(xs, sections);
                        while sections.len() > outer {
                            self.close_section();
                            sections.pop();
                        }
                    }
                },
                Block::BlockQuote(xs) => {
                    self.open("<quote>");
                    self.blocks(xs);
                    self.close("quote");
                }
                Block::CodeBlock(attr, s) => {
                    self.out.push_str(&" ".repeat(self.indent));
                    self.out.push_str("<ab type='codeblock ");
                    if let Some(language) = attr
                        .classes
                        .iter()
                        .find_map(|class| crate::highlight::reference_language(class))
                    {
                        self.out.push_str(language);
                    }
                    self.out.push_str("'>\n");
                    self.text(s);
                    self.out.push_str("\n</ab>\n");
                }
                Block::HorizontalRule => {
                    self.line("<milestone unit=\"undefined\" type=\"separator\" rend=\"line\" />")
                }
                Block::RawBlock(format, value) if format == "tei" => {
                    self.out.push_str(value);
                    self.out.push('\n');
                }
                Block::RawBlock(_, _) => {}
                Block::BulletList(items) => {
                    self.open("<list type=\"unordered\">");
                    self.items(items, 1);
                    self.close("list");
                }
                Block::OrderedList(attributes, items) => {
                    let style = match attributes.style {
                        ListNumberStyle::LowerAlpha => "loweralpha",
                        ListNumberStyle::UpperAlpha => "upperalpha",
                        ListNumberStyle::LowerRoman => "lowerroman",
                        ListNumberStyle::UpperRoman => "upperroman",
                        ListNumberStyle::DefaultStyle
                        | ListNumberStyle::Example
                        | ListNumberStyle::Decimal => "arabic",
                    };
                    self.open(&format!("<list type=\"ordered:{style}\">"));
                    self.items(items, attributes.start);
                    self.close("list");
                }
                Block::LineBlock(lines) => {
                    let joined = lines.join(&Inline::LineBreak);
                    self.paragraph("", &joined);
                }
                Block::Figure(_, caption, content) => {
                    self.blocks(content);
                    self.blocks(&caption.long);
                }
                Block::DefinitionList(items) => {
                    self.open("<list type=\"definition\">");
                    for (term, definitions) in items {
                        self.open("<label>");
                        self.out.push_str(&" ".repeat(self.indent));
                        self.inlines(term);
                        self.out.push('\n');
                        self.close("label");
                        self.open("<item>");
                        self.blocks(&definitions.concat());
                        self.close("item");
                    }
                    self.close("list");
                }
                Block::Table(table) => {
                    self.open("<table>");
                    for row in &table.head.rows {
                        self.row("<row role=\"label\">", row);
                    }
                    for row in table
                        .bodies
                        .iter()
                        .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows))
                        .chain(&table.foot.rows)
                    {
                        self.row("<row>", row);
                    }
                    self.close("table");
                }
            }
        }
    }

    fn items(&mut self, items: &[Vec<Block>], start: i64) {
        for (index, item) in items.iter().enumerate() {
            if index == 0 && start != 1 {
                self.open(&format!("<item n=\"{start}\">"));
            } else {
                self.open("<item>");
            }
            self.blocks(item);
            self.close("item");
        }
    }

    fn row(&mut self, open: &str, row: &Row) {
        self.open(open);
        for cell in &row.cells {
            self.out.push_str(&" ".repeat(self.indent));
            self.out.push_str("<cell>");
            let indent = std::mem::take(&mut self.indent);
            self.blocks(&cell.blocks);
            self.indent = indent;
            if self.out.ends_with('\n') {
                self.out.pop();
            }
            self.out.push_str("</cell>\n");
        }
        self.close("row");
    }

    fn standalone(mut self, document: &Document, blocks: &[Block]) -> String {
        self.out.clear();
        self.out
            .push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<TEI xmlns=\"");
        self.out.push_str(NS);
        self.out.push('"');
        if let Some(MetaValue::String(lang)) = document.metadata.get("lang") {
            self.out.push_str(" xml:lang=\"");
            escape_attr(lang, &mut self.out);
            self.out.push('"');
        }
        self.out
            .push_str(">\n<teiHeader>\n  <fileDesc>\n    <titleStmt>\n      <title>");
        if let Some(MetaValue::Inlines(title)) = document.metadata.get("title") {
            self.inlines(title);
        }
        self.out.push_str("</title>\n");
        if let Some(MetaValue::List(authors)) = document.metadata.get("author") {
            for author in authors {
                self.out.push_str("      <author>");
                if let MetaValue::Inlines(xs) = author {
                    self.inlines(xs);
                } else if let MetaValue::String(s) = author {
                    self.text(s);
                }
                self.out.push_str("</author>\n");
            }
        }
        self.out.push_str("    </titleStmt>\n    <publicationStmt>\n    </publicationStmt>\n    <sourceDesc>\n      <p>Produced by pandoc.</p>\n    </sourceDesc>\n  </fileDesc>\n</teiHeader>\n<text>\n<body>\n");
        self.blocks(blocks);
        self.out.push_str("</body>\n");
        self.out.push_str("</text>\n</TEI>\n");
        self.out
    }
}

fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{9}'
            | '\u{a}'
            | '\u{d}'
            | '\u{20}'..='\u{d7ff}'
            | '\u{e000}'..='\u{fffd}'
            | '\u{10000}'..='\u{10ffff}' => out.push(c),
            _ => out.push('\u{fffd}'),
        }
    }
}

fn escape_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\u{9}'
            | '\u{a}'
            | '\u{d}'
            | '\u{20}'..='\u{d7ff}'
            | '\u{e000}'..='\u{fffd}'
            | '\u{10000}'..='\u{10ffff}' => out.push(c),
            _ => out.push('\u{fffd}'),
        }
    }
}

pub struct TeiWriter;
impl Writer for TeiWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let division = options
            .top_level_division
            .unwrap_or(TopLevelDivision::Default);
        let blocks = crate::passes::section_blocks(document, division)
            .map_err(|message| FormatError::new("tei", message))?;
        let mut tei = Tei {
            out: String::new(),
            indent: 0,
        };
        let output = if options.standalone {
            tei.standalone(document, &blocks)
        } else {
            tei.blocks(&blocks);
            tei.out
        }
        .into_bytes();
        sink.write_main(&output)
            .map_err(|e| FormatError::new("tei", format!("failed writing output: {e}")))
    }
}
