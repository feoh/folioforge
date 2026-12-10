use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, MathType, MetaValue, QuoteType};
use folio_core::resource::ConversionContext;

/// JATS/BITS article output profiles supported by Pandoc's JATS writer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JatsProfile {
    Archiving,
    ArticleAuthoring,
    Publishing,
}

impl JatsProfile {
    fn doctype(self) -> (&'static str, &'static str) {
        match self {
            Self::Archiving => (
                "-//NLM//DTD JATS (Z39.96) Journal Archiving and Interchange DTD v1.2 20190208//EN",
                "JATS-archivearticle1.dtd",
            ),
            Self::ArticleAuthoring => (
                "-//NLM//DTD JATS (Z39.96) Article Authoring DTD v1.2 20190208//EN",
                "JATS-articleauthoring1.dtd",
            ),
            Self::Publishing => (
                "-//NLM//DTD JATS (Z39.96) Journal Publishing DTD v1.2 20190208//EN",
                "JATS-publishing1.dtd",
            ),
        }
    }
}

pub struct JatsWriter {
    pub profile: JatsProfile,
}

impl Writer for JatsWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut out = String::new();
        let mut writer = Xml { out: &mut out };
        if options.standalone {
            writer.standalone(document, self.profile);
        } else {
            writer.blocks(&document.blocks);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
        sink.write_main(out.as_bytes())
            .map_err(|error| FormatError::new("jats", error.to_string()))
    }
}

struct Xml<'a> {
    out: &'a mut String,
}

impl Xml<'_> {
    fn text(&mut self, value: &str) {
        escape_text(value, self.out);
    }

    fn attr(&mut self, name: &str, value: &str) {
        self.out.push(' ');
        self.out.push_str(name);
        self.out.push_str("=\"");
        escape_attr(value, self.out);
        self.out.push('"');
    }

    fn inlines(&mut self, items: &[Inline]) {
        for item in items {
            match item {
                Inline::Str(s) => self.text(s),
                Inline::Space | Inline::SoftBreak => self.out.push(' '),
                Inline::LineBreak => self.out.push_str("<break/>"),
                Inline::Emph(xs) => self.wrap("italic", xs),
                Inline::Underline(xs) => self.wrap("underline", xs),
                Inline::Strong(xs) => self.wrap("bold", xs),
                Inline::Strikeout(xs) => self.wrap("strike", xs),
                Inline::Superscript(xs) => self.wrap("sup", xs),
                Inline::Subscript(xs) => self.wrap("sub", xs),
                Inline::SmallCaps(xs) => self.wrap("sc", xs),
                Inline::Quoted(kind, xs) => {
                    self.out.push_str(if *kind == QuoteType::DoubleQuote {
                        "“"
                    } else {
                        "‘"
                    });
                    self.inlines(xs);
                    self.out.push_str(if *kind == QuoteType::DoubleQuote {
                        "”"
                    } else {
                        "’"
                    });
                }
                Inline::Code(_, s) => {
                    self.out.push_str("<monospace>");
                    self.text(s);
                    self.out.push_str("</monospace>");
                }
                Inline::Math(kind, s) => {
                    if *kind == MathType::DisplayMath {
                        self.out.push_str("<disp-formula><tex-math>");
                    } else {
                        self.out.push_str("<inline-formula><tex-math>");
                    }
                    self.text(s);
                    self.out.push_str(if *kind == MathType::DisplayMath {
                        "</tex-math></disp-formula>"
                    } else {
                        "</tex-math></inline-formula>"
                    });
                }
                Inline::Link(_, xs, target) => {
                    if let Some(id) = target.url.strip_prefix('#') {
                        self.out.push_str("<xref");
                        self.attr("alt", &inlines_plain(xs));
                        self.attr("rid", id);
                        self.out.push('>');
                        self.inlines(xs);
                        self.out.push_str("</xref>");
                    } else {
                        self.out.push_str("<ext-link xlink:href=\"");
                        escape_attr(&target.url, self.out);
                        self.out.push_str("\">");
                        self.inlines(xs);
                        self.out.push_str("</ext-link>");
                    }
                }
                Inline::Image(attr, alt, target) => {
                    self.out.push_str("<inline-graphic xlink:href=\"");
                    escape_attr(&target.url, self.out);
                    self.out.push('"');
                    if !attr.identifier.is_empty() {
                        self.attr("id", &attr.identifier);
                    }
                    self.out.push_str(" />");
                    if !alt.is_empty() {
                        self.out.push_str("<alt-text>");
                        self.inlines(alt);
                        self.out.push_str("</alt-text>");
                    }
                }
                Inline::Note(blocks) => {
                    self.out.push_str("<fn><p>");
                    self.blocks(blocks);
                    self.out.push_str("</p></fn>");
                }
                Inline::Span(attr, xs) => {
                    self.out.push_str("<named-content");
                    if !attr.identifier.is_empty() {
                        self.attr("id", &attr.identifier);
                    }
                    if let Some((_, class)) = attr.classes.first().map(|class| ("", class)) {
                        self.attr("content-type", class);
                    }
                    self.out.push('>');
                    self.inlines(xs);
                    self.out.push_str("</named-content>");
                }
                Inline::Cite(_, xs) => self.inlines(xs),
                Inline::RawInline(format, raw) if format == "jats" || format == "xml" => {
                    self.out.push_str(raw)
                }
                Inline::RawInline(_, raw) => {
                    self.text(raw);
                }
            }
        }
    }

    fn wrap(&mut self, tag: &str, xs: &[Inline]) {
        self.out.push('<');
        self.out.push_str(tag);
        self.out.push('>');
        self.inlines(xs);
        self.out.push_str("</");
        self.out.push_str(tag);
        self.out.push('>');
    }

    fn blocks(&mut self, blocks: &[Block]) {
        let mut sections: Vec<i64> = Vec::new();
        for block in blocks {
            match block {
                Block::Plain(xs) | Block::Para(xs) => {
                    self.out.push_str("<p>");
                    self.inlines(xs);
                    self.out.push_str("</p>\n");
                }
                Block::Header(level, attr, xs) => {
                    let level = (*level).max(1);
                    while sections.last().is_some_and(|open| *open >= level) {
                        self.out.push_str("</sec>\n");
                        sections.pop();
                    }
                    self.out.push_str("<sec");
                    if !attr.identifier.is_empty() {
                        self.attr("id", &attr.identifier);
                    }
                    self.out.push_str("><title>");
                    self.inlines(xs);
                    self.out.push_str("</title>\n");
                    sections.push(level);
                }
                Block::CodeBlock(_, text) => {
                    self.out.push_str("<code><preformat>");
                    self.text(text);
                    self.out.push_str("</preformat></code>\n");
                }
                Block::RawBlock(format, raw) if format == "jats" || format == "xml" => {
                    self.out.push_str(raw)
                }
                Block::RawBlock(_, raw) => {
                    self.out.push_str("<p>");
                    self.text(raw);
                    self.out.push_str("</p>\n");
                }
                Block::BlockQuote(xs) => {
                    self.out.push_str("<disp-quote>");
                    self.blocks(xs);
                    self.out.push_str("</disp-quote>\n");
                }
                Block::BulletList(items) | Block::OrderedList(_, items) => {
                    self.out.push_str("<list");
                    if matches!(block, Block::OrderedList(..)) {
                        self.attr("list-type", "order");
                    } else {
                        self.attr("list-type", "bullet");
                    }
                    self.out.push('>');
                    for item in items {
                        self.out.push_str("<list-item>");
                        self.blocks(item);
                        self.out.push_str("</list-item>");
                    }
                    self.out.push_str("</list>\n");
                }
                Block::LineBlock(lines) => {
                    self.out.push_str("<p>");
                    for (index, line) in lines.iter().enumerate() {
                        if index > 0 {
                            self.out.push_str("<break/>");
                        }
                        self.inlines(line);
                    }
                    self.out.push_str("</p>\n");
                }
                Block::HorizontalRule => self.out.push_str("<hr/>\n"),
                Block::Div(_, xs) => self.blocks(xs),
                Block::DefinitionList(items) => {
                    for (term, defs) in items {
                        self.out.push_str("<def-list><def-item><term>");
                        self.inlines(term);
                        self.out.push_str("</term>");
                        for def in defs {
                            self.out.push_str("<def>");
                            self.blocks(def);
                            self.out.push_str("</def>");
                        }
                        self.out.push_str("</def-item></def-list>");
                    }
                }
                Block::Figure(attr, caption, content) => {
                    self.out.push_str("<fig");
                    if !attr.identifier.is_empty() {
                        self.attr("id", &attr.identifier);
                    }
                    self.out.push_str(">\n");
                    if !caption.long.is_empty() {
                        self.out.push_str("  <caption>");
                        for block in &caption.long {
                            match block {
                                Block::Plain(xs) | Block::Para(xs) => {
                                    self.out.push_str("<p>");
                                    self.inlines(xs);
                                    self.out.push_str("</p>");
                                }
                                other => self.blocks(std::slice::from_ref(other)),
                            }
                        }
                        self.out.push_str("</caption>\n");
                    } else if let Some(short) = &caption.short {
                        self.out.push_str("  <caption><p>");
                        self.inlines(short);
                        self.out.push_str("</p></caption>\n");
                    }
                    for child in content {
                        if let Block::Plain(xs) | Block::Para(xs) = child {
                            if let Some(Inline::Image(_, alt, target)) = xs.first() {
                                self.out
                                    .push_str("  <graphic mimetype=\"image\" mime-subtype=\"");
                                escape_attr(image_subtype(&target.url), self.out);
                                self.out.push_str("\" xlink:href=\"");
                                escape_attr(&target.url, self.out);
                                self.out.push_str("\">\n");
                                if !alt.is_empty() {
                                    self.out.push_str("    <alt-text>");
                                    self.inlines(alt);
                                    self.out.push_str("</alt-text>\n");
                                }
                                self.out.push_str("  </graphic>\n");
                            } else {
                                self.blocks(std::slice::from_ref(child));
                            }
                        } else {
                            self.blocks(std::slice::from_ref(child));
                        }
                    }
                    self.out.push_str("</fig>\n");
                }
                Block::Table(table) => {
                    self.out.push_str("<table-wrap><table><tbody>");
                    for row in table
                        .head
                        .rows
                        .iter()
                        .chain(table.bodies.iter().flat_map(|body| {
                            body.intermediate_head.iter().chain(body.body_rows.iter())
                        }))
                        .chain(table.foot.rows.iter())
                    {
                        self.out.push_str("<tr>");
                        for cell in &row.cells {
                            self.out.push_str("<td>");
                            self.blocks(&cell.blocks);
                            self.out.push_str("</td>");
                        }
                        self.out.push_str("</tr>");
                    }
                    self.out.push_str("</tbody></table>");
                    if !table.caption.long.is_empty() {
                        self.out.push_str("<caption>");
                        self.blocks(&table.caption.long);
                        self.out.push_str("</caption>");
                    }
                    self.out.push_str("</table-wrap>\n");
                }
            }
        }
        for _ in sections {
            self.out.push_str("</sec>\n");
        }
    }

    fn standalone(&mut self, doc: &Document, profile: JatsProfile) {
        let (public, system) = profile.doctype();
        self.out
            .push_str("<?xml version=\"1.0\" encoding=\"utf-8\" ?>\n<!DOCTYPE article PUBLIC \"");
        self.out.push_str(public);
        self.out.push_str("\"\n                  \"");
        self.out.push_str(system);
        self.out.push_str("\">\n<article xmlns:mml=\"http://www.w3.org/1998/Math/MathML\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" dtd-version=\"1.2\" article-type=\"other\">\n<front>\n");
        let title = doc.metadata.get("title");
        self.out
            .push_str("<article-meta><title-group><article-title>");
        if let Some(MetaValue::Inlines(xs)) = title {
            self.inlines(xs);
        }
        self.out.push_str("</article-title></title-group>");
        if let Some(MetaValue::List(authors)) = doc.metadata.get("author") {
            self.out.push_str("<contrib-group>");
            for author in authors {
                self.out
                    .push_str("<contrib contrib-type=\"author\"><name><given-names>");
                meta_inline(self, author);
                self.out.push_str("</given-names></name></contrib>");
            }
            self.out.push_str("</contrib-group>");
        }
        if let Some(MetaValue::Blocks(blocks)) = doc.metadata.get("abstract") {
            self.out.push_str("<abstract>");
            self.blocks(blocks);
            self.out.push_str("</abstract>");
        }
        self.out.push_str("</article-meta></front>\n<body>\n");
        self.blocks(&doc.blocks);
        self.out.push_str("</body>\n</article>\n");
    }
}

fn inlines_plain(inlines: &[Inline]) -> String {
    let mut result = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(text) => result.push_str(text),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => result.push(' '),
            _ => {}
        }
    }
    result
}

fn image_subtype(url: &str) -> &str {
    match url
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "png",
        "jpg" | "jpeg" => "jpeg",
        "gif" => "gif",
        "svg" => "svg+xml",
        "tif" | "tiff" => "tiff",
        _ => "unknown",
    }
}

fn meta_inline(xml: &mut Xml<'_>, value: &MetaValue) {
    match value {
        MetaValue::Inlines(xs) => xml.inlines(xs),
        MetaValue::String(s) => xml.text(s),
        _ => {}
    }
}

fn escape_text(text: &str, out: &mut String) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
}
fn escape_attr(text: &str, out: &mut String) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
}
