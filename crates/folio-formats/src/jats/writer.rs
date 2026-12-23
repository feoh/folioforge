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
        let numbered;
        let document = if options.number_sections {
            numbered = crate::passes::annotate_section_numbers(document, &[]);
            &numbered
        } else {
            document
        };
        let mut out = String::new();
        let mut writer = Xml {
            number_sections: options.number_sections,
            out: &mut out,
            indent: 0,
        };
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
    number_sections: bool,
    out: &'a mut String,
    indent: usize,
}

impl Xml<'_> {
    fn text(&mut self, value: &str) {
        escape_text(value, self.out);
    }

    fn line_indent(&mut self) {
        self.out.push_str(&" ".repeat(self.indent));
    }

    fn attr(&mut self, name: &str, value: &str) {
        self.out.push(' ');
        self.out.push_str(name);
        self.out.push_str("=\"");
        escape_attr(value, self.out);
        self.out.push('"');
    }

    fn inlines(&mut self, items: &[Inline]) {
        let mut after_omitted_raw = false;
        for item in items {
            if matches!(item, Inline::RawInline(format, _) if format != "jats" && format != "xml") {
                after_omitted_raw = true;
                continue;
            }
            if after_omitted_raw
                && matches!(item, Inline::Space | Inline::SoftBreak)
                && self.out.chars().last().is_some_and(char::is_whitespace)
            {
                after_omitted_raw = false;
                continue;
            }
            after_omitted_raw = false;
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
                Inline::Math(kind, source) => self.math_formula(*kind, source),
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
                Inline::RawInline(_, _) => {}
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
                    self.line_indent();
                    self.out.push_str("<p>");
                    self.inlines(xs);
                    self.out.push_str("</p>\n");
                }
                Block::Header(level, attr, xs) => {
                    let level = (*level).max(1);
                    while sections.last().is_some_and(|open| *open >= level) {
                        self.indent = self.indent.saturating_sub(2);
                        self.line_indent();
                        self.out.push_str("</sec>\n");
                        sections.pop();
                    }
                    self.line_indent();
                    self.out.push_str("<sec");
                    if !attr.identifier.is_empty() {
                        self.attr("id", &attr.identifier);
                    }
                    self.out.push_str(">\n");
                    self.indent += 2;
                    if self.number_sections
                        && let Some(number) = crate::passes::section_number(attr)
                    {
                        self.line_indent();
                        self.out.push_str("<label>");
                        self.text(number);
                        self.out.push_str("</label>\n");
                    }
                    self.line_indent();
                    self.out.push_str("<title>");
                    self.inlines(xs);
                    self.out.push_str("</title>\n");
                    sections.push(level);
                }
                Block::CodeBlock(_, text) => {
                    self.line_indent();
                    self.out.push_str("<code><preformat>");
                    self.text(text);
                    self.out.push_str("</preformat></code>\n");
                }
                Block::RawBlock(format, raw) if format == "jats" || format == "xml" => {
                    self.line_indent();
                    self.out.push_str(raw)
                }
                Block::RawBlock(_, _) => {}
                Block::BlockQuote(xs) => {
                    self.line_indent();
                    self.out.push_str("<disp-quote>\n");
                    self.indent += 2;
                    self.blocks(xs);
                    self.indent -= 2;
                    self.line_indent();
                    self.out.push_str("</disp-quote>\n");
                }
                Block::BulletList(items) | Block::OrderedList(_, items) => {
                    self.line_indent();
                    self.out.push_str("<list");
                    if matches!(block, Block::OrderedList(..)) {
                        self.attr("list-type", "order");
                    } else {
                        self.attr("list-type", "bullet");
                    }
                    self.out.push_str(">\n");
                    self.indent += 2;
                    for item in items {
                        self.line_indent();
                        self.out.push_str("<list-item>\n");
                        self.indent += 2;
                        self.blocks(item);
                        self.indent -= 2;
                        self.line_indent();
                        self.out.push_str("</list-item>\n");
                    }
                    self.indent -= 2;
                    self.line_indent();
                    self.out.push_str("</list>\n");
                }
                Block::LineBlock(lines) => {
                    self.line_indent();
                    self.out.push_str("<p>");
                    for (index, line) in lines.iter().enumerate() {
                        if index > 0 {
                            self.out.push_str("<break/>");
                        }
                        self.inlines(line);
                    }
                    self.out.push_str("</p>\n");
                }
                Block::HorizontalRule => {
                    self.line_indent();
                    self.out.push_str("<hr/>\n");
                }
                Block::Div(attr, xs) if attr.identifier != "refs" => self.blocks(xs),
                Block::Div(_, _) => {}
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
                    self.line_indent();
                    self.out.push_str("<table-wrap>\n");
                    self.indent += 2;
                    if !table.caption.long.is_empty() {
                        self.line_indent();
                        self.out.push_str("<caption>\n");
                        self.indent += 2;
                        self.blocks(&table.caption.long);
                        self.indent -= 2;
                        self.line_indent();
                        self.out.push_str("</caption>\n");
                    }
                    self.line_indent();
                    self.out.push_str("<table>\n");
                    self.indent += 2;
                    if table.columns.iter().any(|column| column.width.is_some()) {
                        self.line_indent();
                        self.out.push_str("<colgroup>\n");
                        self.indent += 2;
                        for column in &table.columns {
                            self.line_indent();
                            self.out.push_str("<col");
                            if let Some(width) = column.width {
                                self.attr("width", &format!("{}%", (width * 100.0).round() as i64));
                            }
                            self.out.push_str(" />\n");
                        }
                        self.indent -= 2;
                        self.line_indent();
                        self.out.push_str("</colgroup>\n");
                    }
                    if !table.head.rows.is_empty() {
                        self.line_indent();
                        self.out.push_str("<thead>\n");
                        self.indent += 2;
                        self.table_rows(&table.head.rows, "th");
                        for body in &table.bodies {
                            self.table_rows(&body.intermediate_head, "th");
                        }
                        self.indent -= 2;
                        self.line_indent();
                        self.out.push_str("</thead>\n");
                    }
                    if table.bodies.iter().any(|body| !body.body_rows.is_empty()) {
                        self.line_indent();
                        self.out.push_str("<tbody>\n");
                        self.indent += 2;
                        for body in &table.bodies {
                            self.table_rows(&body.body_rows, "td");
                        }
                        self.indent -= 2;
                        self.line_indent();
                        self.out.push_str("</tbody>\n");
                    }
                    if !table.foot.rows.is_empty() {
                        self.line_indent();
                        self.out.push_str("<tfoot>\n");
                        self.indent += 2;
                        self.table_rows(&table.foot.rows, "td");
                        self.indent -= 2;
                        self.line_indent();
                        self.out.push_str("</tfoot>\n");
                    }
                    self.indent -= 2;
                    self.line_indent();
                    self.out.push_str("</table>\n");
                    self.indent -= 2;
                    self.line_indent();
                    self.out.push_str("</table-wrap>\n");
                }
            }
        }
        for _ in sections {
            self.indent = self.indent.saturating_sub(2);
            self.line_indent();
            self.out.push_str("</sec>\n");
        }
    }

    fn table_rows(&mut self, rows: &[folio_core::model::Row], cell_tag: &str) {
        for row in rows {
            self.line_indent();
            self.out.push_str("<tr>\n");
            self.indent += 2;
            for cell in &row.cells {
                self.line_indent();
                self.out.push('<');
                self.out.push_str(cell_tag);
                if let Some(alignment) = table_alignment(cell.alignment) {
                    self.attr("align", alignment);
                }
                self.out.push('>');
                for block in &cell.blocks {
                    match block {
                        Block::Plain(inlines) => self.inlines(inlines),
                        Block::Para(inlines) => {
                            self.out.push_str("<p>");
                            self.inlines(inlines);
                            self.out.push_str("</p>");
                        }
                        other => self.blocks(std::slice::from_ref(other)),
                    }
                }
                self.out.push_str("</");
                self.out.push_str(cell_tag);
                self.out.push_str(">\n");
            }
            self.indent -= 2;
            self.line_indent();
            self.out.push_str("</tr>\n");
        }
    }

    fn math_formula(&mut self, kind: MathType, source: &str) {
        let display = if kind == MathType::DisplayMath {
            "block"
        } else {
            "inline"
        };
        let formula = if kind == MathType::DisplayMath {
            "disp-formula"
        } else {
            "inline-formula"
        };
        self.out.push('<');
        self.out.push_str(formula);
        self.out.push_str("><alternatives>\n<tex-math><![CDATA[");
        self.out.push_str(&source.replace("]]>", "]]]]><![CDATA[>"));
        self.out.push_str("]]></tex-math>");
        if let Ok(mathml) = crate::math::tex_to_mathml(source, kind) {
            if let Some((_, body)) = mathml.split_once("<semantics>") {
                if let Some((body, _)) = body.split_once("<annotation") {
                    self.out.push('\n');
                    self.out.push_str("<mml:math display=\"");
                    self.out.push_str(display);
                    self.out
                        .push_str("\" xmlns:mml=\"http://www.w3.org/1998/Math/MathML\">");
                    self.out.push_str(&prefix_math_tags(body));
                    self.out.push_str("</mml:math>");
                }
            }
        }
        self.out.push_str("</alternatives></");
        self.out.push_str(formula);
        self.out.push('>');
    }

    fn standalone(&mut self, doc: &Document, profile: JatsProfile) {
        let (public, system) = profile.doctype();
        self.out
            .push_str("<?xml version=\"1.0\" encoding=\"utf-8\" ?>\n<!DOCTYPE article PUBLIC \"");
        self.out.push_str(public);
        self.out.push_str("\"\n                  \"");
        self.out.push_str(system);
        self.out.push_str("\">\n<article xmlns:mml=\"http://www.w3.org/1998/Math/MathML\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" dtd-version=\"1.2\" article-type=\"other\">\n<front>\n");
        if profile != JatsProfile::ArticleAuthoring {
            self.out.push_str("<journal-meta>\n<journal-id></journal-id>\n<journal-title-group>\n</journal-title-group>\n<issn></issn>\n<publisher>\n<publisher-name></publisher-name>\n</publisher>\n</journal-meta>\n");
        }
        self.out.push_str("<article-meta>\n");
        if let Some(MetaValue::Inlines(xs)) = doc.metadata.get("title") {
            self.out.push_str("<title-group>\n<article-title>");
            self.inlines(xs);
            self.out.push_str("</article-title>\n</title-group>\n");
        }
        if let Some(MetaValue::List(authors)) = doc.metadata.get("author") {
            self.out.push_str("<contrib-group>\n");
            for author in authors {
                self.out.push_str("<contrib contrib-type=\"author\">\n");
                self.contributor(author);
                self.out.push_str("</contrib>\n");
            }
            self.out.push_str("</contrib-group>\n");
        }
        self.out.push_str("<permissions>\n</permissions>\n");
        if let Some(MetaValue::Blocks(blocks)) = doc.metadata.get("abstract") {
            self.out.push_str("<abstract>\n");
            self.blocks(blocks);
            self.out.push_str("</abstract>\n");
        }
        self.out.push_str("</article-meta>\n</front>\n<body>\n");
        self.blocks(&doc.blocks);
        if !has_body_blocks(&doc.blocks) {
            self.out.push('\n');
        }
        self.out.push_str("</body>\n<back>\n");
        self.references(doc);
        self.out.push_str("</back>\n</article>\n");
    }

    fn references(&mut self, doc: &Document) {
        if !has_references_div(&doc.blocks) {
            return;
        }
        self.out.push_str("<ref-list>\n  <title></title>\n");
        self.indent = 2;
        self.reference_div_content(&doc.blocks);
        self.indent = 0;
        self.out.push_str("</ref-list>\n");
    }

    fn reference_div_content(&mut self, blocks: &[Block]) {
        for block in blocks {
            match block {
                Block::Div(attributes, children) if attributes.identifier == "refs" => {
                    self.blocks(children);
                }
                Block::Div(_, children) | Block::BlockQuote(children) => {
                    self.reference_div_content(children);
                }
                _ => {}
            }
        }
    }

    fn contributor(&mut self, author: &MetaValue) {
        if let MetaValue::Map(fields) = author {
            let given = fields.get("given-names");
            let surname = fields.get("surname");
            if given.is_some() || surname.is_some() {
                self.out.push_str("<name>\n");
                self.out.push_str("<surname>");
                if let Some(surname) = surname {
                    meta_inline(self, surname);
                }
                self.out.push_str("</surname>\n<given-names>");
                if let Some(given) = given {
                    meta_inline(self, given);
                }
                self.out.push_str("</given-names>\n</name>\n");
            } else if let Some(name) = fields.get("name") {
                self.out.push_str("<string-name>");
                meta_inline(self, name);
                self.out.push_str("</string-name>\n");
            } else {
                // Pandoc's JATS writer falls back to the truth value of an
                // unrecognized author map rather than projecting its fields.
                self.out.push_str("<string-name>true</string-name>\n");
            }
            if fields.contains_key("affiliation") {
                self.out.push_str("<aff id=\"aff-\">\n<institution-wrap>\n<institution></institution>\n</institution-wrap>\n</aff>\n");
            }
        } else {
            self.out.push_str("<string-name>");
            meta_inline(self, author);
            self.out.push_str("</string-name>\n");
        }
    }
}

fn has_body_blocks(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::Div(attributes, _) if attributes.identifier == "refs" => false,
        Block::Div(_, children) | Block::BlockQuote(children) => has_body_blocks(children),
        _ => true,
    })
}

fn has_references_div(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::Div(attributes, children) => {
            attributes.identifier == "refs" || has_references_div(children)
        }
        Block::BlockQuote(children) => has_references_div(children),
        _ => false,
    })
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

fn table_alignment(alignment: folio_core::model::Alignment) -> Option<&'static str> {
    match alignment {
        folio_core::model::Alignment::Left => Some("left"),
        folio_core::model::Alignment::Right => Some("right"),
        folio_core::model::Alignment::Center => Some("center"),
        folio_core::model::Alignment::Default => None,
    }
}

fn prefix_math_tags(source: &str) -> String {
    let mut output = String::with_capacity(source.len() + 32);
    let mut rest = source;
    while let Some(start) = rest.find('<') {
        output.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            output.push_str(&rest[start..]);
            return output;
        };
        let tag = &rest[start + 1..start + end];
        if let Some(name) = tag.strip_prefix('/') {
            output.push_str("</mml:");
            output.push_str(name);
            output.push('>');
        } else {
            output.push_str("<mml:");
            output.push_str(tag);
            output.push('>');
        }
        rest = &rest[start + end + 1..];
    }
    output.push_str(rest);
    output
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
