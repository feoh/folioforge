//! TEI Simple output writer.

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, MetaValue, QuoteType};
use folio_core::resource::ConversionContext;

const NS: &str = "http://www.tei-c.org/ns/1.0";

#[derive(Default)]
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

    fn inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            match inline {
                Inline::Str(s) => self.text(s),
                Inline::Space | Inline::SoftBreak => self.out.push(' '),
                Inline::LineBreak => self.out.push_str("<lb/>"),
                Inline::Emph(xs) => self.wrap_inline("emph", xs),
                Inline::Underline(xs) => self.wrap_inline("hi rend=\"underline\"", xs),
                Inline::Strong(xs) => self.wrap_inline("hi rend=\"bold\"", xs),
                Inline::Strikeout(xs) => self.wrap_inline("hi rend=\"strikethrough\"", xs),
                Inline::Superscript(xs) => self.wrap_inline("hi rend=\"superscript\"", xs),
                Inline::Subscript(xs) => self.wrap_inline("hi rend=\"subscript\"", xs),
                Inline::SmallCaps(xs) => self.wrap_inline("hi rend=\"smallcaps\"", xs),
                Inline::Quoted(kind, xs) => {
                    self.out.push(if *kind == QuoteType::DoubleQuote {
                        '“'
                    } else {
                        '‘'
                    });
                    self.inlines(xs);
                    self.out.push(if *kind == QuoteType::DoubleQuote {
                        '”'
                    } else {
                        '’'
                    });
                }
                Inline::Code(_, s) => {
                    self.out.push_str("<code>");
                    self.text(s);
                    self.out.push_str("</code>");
                }
                Inline::Math(_, s) => {
                    self.out.push_str("<formula>");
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
                Inline::Image(attr, xs, target) => {
                    self.out.push_str("<figure>\n    <head>");
                    self.inlines(xs);
                    self.out.push_str("</head>\n    <graphic url=\"");
                    escape_attr(&target.url, &mut self.out);
                    self.out.push('"');
                    if !attr.identifier.is_empty() {
                        self.attr("xml:id", &attr.identifier);
                    }
                    self.out.push_str(" />\n  </figure>");
                }
                Inline::Note(blocks) => {
                    self.out.push_str("<note>\n");
                    self.indent += 4;
                    self.blocks(blocks);
                    self.indent -= 4;
                    self.out.push_str("  </note>");
                }
                Inline::Span(attr, xs) => {
                    self.out.push_str("<seg");
                    if !attr.identifier.is_empty() {
                        self.attr("xml:id", &attr.identifier);
                    }
                    self.out.push('>');
                    self.inlines(xs);
                    self.out.push_str("</seg>");
                }
                Inline::Cite(_, xs) => self.inlines(xs),
                Inline::RawInline(format, value) if format == "tei" => self.out.push_str(value),
                Inline::RawInline(_, _) => {}
            }
        }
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

    fn blocks(&mut self, blocks: &[Block]) {
        let mut sections: Vec<i64> = Vec::new();
        for block in blocks {
            match block {
                Block::Plain(xs) | Block::Para(xs) => {
                    let spaces = self.indent + sections.len() * 2;
                    self.out.push_str(&" ".repeat(spaces));
                    self.out.push_str("<p>");
                    self.inlines(xs);
                    self.out.push_str("</p>\n");
                }
                Block::Header(level, attr, xs) => {
                    let level = (*level).clamp(1, 6);
                    while sections.last().is_some_and(|open| *open >= level) {
                        self.out.push_str("</div>\n");
                        sections.pop();
                    }
                    sections.push(level);
                    self.out.push_str("<div type=\"level");
                    self.out.push_str(&level.to_string());
                    self.out.push('\"');
                    if !attr.identifier.is_empty() {
                        self.attr("xml:id", &attr.identifier);
                    }
                    self.out.push_str(">\n  <head>");
                    self.inlines(xs);
                    self.out.push_str("</head>\n");
                }
                Block::Div(attr, xs) => {
                    self.out.push_str("<div");
                    if !attr.identifier.is_empty() {
                        self.attr("xml:id", &attr.identifier);
                    }
                    if let Some((_, typ)) = attr.key_values.iter().find(|(k, _)| k == "type") {
                        self.attr("type", typ);
                    }
                    self.out.push_str(">\n");
                    self.blocks(xs);
                    self.out.push_str("</div>\n");
                }
                Block::BlockQuote(xs) => {
                    self.out.push_str("<quote>\n");
                    self.blocks(xs);
                    self.out.push_str("</quote>\n");
                }
                Block::CodeBlock(_, s) => {
                    self.out.push_str("<ab>");
                    self.text(s);
                    self.out.push_str("</ab>\n");
                }
                Block::HorizontalRule => self.out.push_str("<milestone unit=\"rule\"/>\n"),
                Block::RawBlock(format, value) if format == "tei" => {
                    self.out.push_str(value);
                    self.out.push('\n');
                }
                Block::RawBlock(_, _) => {}
                Block::BulletList(items) | Block::OrderedList(_, items) => {
                    self.out.push_str("<list>\n");
                    for item in items {
                        self.out.push_str("<item>");
                        self.blocks(item);
                        self.out.push_str("</item>\n");
                    }
                    self.out.push_str("</list>\n");
                }
                Block::LineBlock(lines) => {
                    self.out.push_str("<lg>");
                    for line in lines {
                        self.out.push_str("<l>");
                        self.inlines(line);
                        self.out.push_str("</l>");
                    }
                    self.out.push_str("</lg>\n");
                }
                Block::Figure(attr, caption, content) => {
                    self.out.push_str("<figure");
                    if !attr.identifier.is_empty() {
                        self.attr("xml:id", &attr.identifier);
                    }
                    self.out.push('>');
                    self.blocks(content);
                    if !caption.long.is_empty() {
                        self.out.push_str("<figDesc>");
                        self.blocks(&caption.long);
                        self.out.push_str("</figDesc>");
                    }
                    self.out.push_str("</figure>\n");
                }
                Block::DefinitionList(items) => {
                    self.out.push_str("<list type=\"gloss\">");
                    for (term, defs) in items {
                        self.out.push_str("<label>");
                        self.inlines(term);
                        self.out.push_str("</label>");
                        for def in defs {
                            self.out.push_str("<item>");
                            self.blocks(def);
                            self.out.push_str("</item>");
                        }
                    }
                    self.out.push_str("</list>\n");
                }
                Block::Table(table) => {
                    self.out.push_str("<table>");
                    for row in table
                        .head
                        .rows
                        .iter()
                        .chain(table.bodies.iter().flat_map(|body| {
                            body.intermediate_head.iter().chain(body.body_rows.iter())
                        }))
                        .chain(table.foot.rows.iter())
                    {
                        self.out.push_str("<row>");
                        for cell in &row.cells {
                            self.out.push_str("<cell>");
                            self.blocks(&cell.blocks);
                            self.out.push_str("</cell>");
                        }
                        self.out.push_str("</row>");
                    }
                    self.out.push_str("</table>\n");
                }
            }
        }
        for _ in sections {
            self.out.push_str("</div>\n");
        }
    }

    fn standalone(mut self, document: &Document) -> String {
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
        self.blocks(&document.blocks);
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
        let mut tei = Tei::default();
        let output = if options.standalone {
            tei.standalone(document)
        } else {
            tei.blocks(&document.blocks);
            tei.out
        }
        .into_bytes();
        sink.write_main(&output)
            .map_err(|e| FormatError::new("tei", format!("failed writing output: {e}")))
    }
}
