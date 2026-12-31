//! DocBook 4 and 5 output from the shared document model.
use crate::highlight::CustomSyntaxDefinition;
use crate::html::page::author_lines;
use crate::layout::Doc;
use crate::math::UnconvertedMath;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, TopLevelDivision, Writer};
use crate::template::{self, FragmentWriter};
use crate::xml_doc::{
    Attributes, XmlDoc, attribute, blocks_to_inlines, code_language, dimension, email_link, escape,
    image_address, is_tight, numbered_sections, section_parts, simple_table, text_of, uses_mathml,
    visit_blocks, xml_id,
};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Document, Inline, ListAttributes, ListNumberStyle, MathType,
    Table, Target,
};
use folio_core::resource::ConversionContext;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocBookVersion {
    V4,
    V5,
}

#[derive(Clone, Copy, Debug)]
pub struct DocBookWriter(pub DocBookVersion);

const NAMESPACES: [(&str, &str); 2] = [
    ("xmlns", "http://docbook.org/ns/docbook"),
    ("xmlns:xlink", "http://www.w3.org/1999/xlink"),
];

/// Most layout tokens in one document. Figures with several blocks repeat
/// their content, so nesting them grows the output quickly.
const MAX_TOKENS: usize = 50_000_000;

impl Writer for DocBookWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        self.write_owned(document.clone(), options, context, sink)
    }

    fn write_owned(
        &self,
        mut document: Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let unconverted_math = UnconvertedMath::default();
        let mut writer = DocBook {
            doc: XmlDoc::new(options),
            version: self.0,
            division: options
                .top_level_division
                .unwrap_or(TopLevelDivision::Default),
            standalone: template::is_wanted(options),
            mathml: uses_mathml(options),
            identifier_prefix: &options.identifier_prefix,
            definitions: &options.syntax_definition,
            unconverted_math: &unconverted_math,
        };
        let variables = if writer.standalone {
            let mut metadata = template::metadata_context(&document, options, &mut writer)?;
            let authors = writer.authors(&document)?;
            metadata.insert("author", authors);
            Some(template::with_user_variables(metadata, options)?)
        } else {
            // The reference converts the authors also for a fragment, which
            // shows in its warnings.
            writer.authors(&document)?;
            None
        };
        let content = numbered_sections(std::mem::take(&mut document.blocks), writer.division)
            .map_err(error)?;
        writer.blocks(&content)?;
        drop(content);
        unconverted_math.warn(context);
        let output = if let Some(mut variables) = variables {
            variables.define("mathml", writer.mathml);
            let format = match self.0 {
                DocBookVersion::V4 => "docbook4",
                DocBookVersion::V5 => "docbook5",
            };
            template::fill(format, options, variables, writer.doc.into_doc())?
        } else {
            writer.doc.render()
        };
        sink.write_main(output.as_bytes())
            .map_err(|e| error(format!("failed writing output: {e}")))
    }
}

fn error(message: impl Into<String>) -> FormatError {
    FormatError::new("docbook", message)
}

fn line_is_empty(line: &[Inline]) -> bool {
    line.iter()
        .all(|inline| matches!(inline, Inline::Str(text) if text.is_empty()))
}

struct DocBook<'a> {
    doc: XmlDoc,
    version: DocBookVersion,
    division: TopLevelDivision,
    standalone: bool,
    /// Whether math is MathML rather than ordinary text.
    mathml: bool,
    identifier_prefix: &'a str,
    definitions: &'a [CustomSyntaxDefinition],
    unconverted_math: &'a UnconvertedMath,
}

impl FragmentWriter for DocBook<'_> {
    fn keeps_last_space(&self) -> bool {
        true
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let empty = self.doc.nested();
        let outer = std::mem::replace(&mut self.doc, empty);
        DocBook::inlines(self, inlines);
        Ok(std::mem::replace(&mut self.doc, outer).into_doc())
    }

    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        // Each value has headings of its own.
        let blocks = &numbered_sections(blocks.to_vec(), self.division).map_err(error)?;
        let empty = self.doc.nested();
        let outer = std::mem::replace(&mut self.doc, empty);
        let result = DocBook::blocks(self, blocks);
        let content = std::mem::replace(&mut self.doc, outer);
        result.map(|()| content.into_doc())
    }
}

impl DocBook<'_> {
    /// The authors, with the last word of each name as the surname. Like the
    /// reference, take the markup of a name for text.
    fn authors(&mut self, document: &Document) -> Result<Vec<Doc>, FormatError> {
        let names = author_lines(document);
        let mut authors = Vec::with_capacity(names.len());
        for name in names {
            let name = FragmentWriter::inlines(self, &name)?.render(None);
            authors.push(self.author(&name));
        }
        Ok(authors)
    }

    fn author(&self, name: &str) -> Doc {
        let mut doc = self.doc.nested();
        doc.open_block("personname", &[]);
        if let Some((surname, first)) = name.split_once(',') {
            doc.element_text("firstname", &[], &format!(",{first}"));
            doc.element_text("surname", &[], surname);
        } else {
            let words = name.split_whitespace().collect::<Vec<_>>();
            if words.len() < 2 {
                doc.element_text("firstname", &[], "");
                doc.fresh_line();
                doc.element_text("surname", &[], name);
            } else {
                let (surname, first) = words.split_last().unwrap();
                doc.element_text("firstname", &[], &first.join(" "));
                doc.fresh_line();
                doc.element_text("surname", &[], surname);
            }
        }
        doc.close_block("personname");
        doc.into_doc()
    }

    fn id_name(&self) -> &'static str {
        match self.version {
            DocBookVersion::V4 => "id",
            DocBookVersion::V5 => "xml:id",
        }
    }

    fn id_attribute(&self, identifier: &str) -> Attributes {
        if identifier.is_empty() {
            Vec::new()
        } else {
            vec![attribute(self.id_name(), self.prefixed_id(identifier))]
        }
    }

    fn prefixed_id(&self, identifier: &str) -> String {
        format!("{}{}", self.identifier_prefix, xml_id(identifier))
    }

    fn id_and_role(&self, attr: &Attr) -> Attributes {
        let mut attributes = Vec::new();
        if !attr.identifier.is_empty() {
            attributes.push(attribute("id", self.prefixed_id(&attr.identifier)));
        }
        if !attr.classes.is_empty() {
            attributes.push(attribute("role", attr.classes.join(" ")));
        }
        attributes
    }

    fn blocks(&mut self, blocks: &[Block]) -> Result<(), FormatError> {
        for block in blocks {
            self.block(block)?;
        }
        Ok(())
    }

    /// Blocks of a container that holds paragraphs, not bare text.
    fn paragraphs(&mut self, blocks: &[Block]) -> Result<(), FormatError> {
        for block in blocks {
            match block {
                Block::Plain(inlines) => {
                    self.doc.fresh_line();
                    self.paragraph(&[], inlines);
                    self.doc.fresh_line();
                }
                other => self.block(other)?,
            }
        }
        Ok(())
    }

    fn paragraph(&mut self, attributes: &[(String, String)], inlines: &[Inline]) {
        if has_line_break(inlines) {
            self.doc.flush_start();
            self.doc.unwrapped_start();
            self.element("literallayout", attributes, inlines);
            self.doc.unwrapped_end();
            self.doc.flush_end();
        } else {
            self.doc.open_block("para", attributes);
            self.inlines(inlines);
            self.doc.close_block("para");
        }
    }

    fn block(&mut self, block: &Block) -> Result<(), FormatError> {
        if self.doc.token_count() > MAX_TOKENS {
            return Err(error("output exceeds the size limit"));
        }
        self.doc.fresh_line();
        match block {
            Block::Plain(inlines) => self.inlines(inlines),
            Block::Para(inlines) => self.paragraph(&[], inlines),
            Block::LineBlock(lines) => {
                self.doc.open("literallayout", &[]);
                let start = lines
                    .iter()
                    .position(|line| !line_is_empty(line))
                    .unwrap_or(0);
                let end = lines
                    .iter()
                    .rposition(|line| !line_is_empty(line))
                    .map_or(start, |index| index + 1);
                for (index, line) in lines[start..end].iter().enumerate() {
                    if index > 0 {
                        self.doc.fresh_line();
                    }
                    self.inlines(line);
                }
                self.doc.close("literallayout");
            }
            // Only headings that open a section are written.
            Block::Header(..) | Block::HorizontalRule => {}
            Block::Div(attr, children) => {
                if section_parts(block).is_some() {
                    self.section(block)?;
                } else {
                    self.division(attr, children)?;
                }
            }
            Block::BlockQuote(children) => {
                self.doc.open_block("blockquote", &[]);
                self.blocks(children)?;
                self.doc.close_block("blockquote");
            }
            Block::CodeBlock(attr, code) => {
                let language = code_language(attr, self.definitions)
                    .map(|language| attribute("language", language))
                    .into_iter()
                    .collect::<Vec<_>>();
                self.doc.open("programlisting", &language);
                self.doc.fresh_line();
                self.doc.flush_start();
                self.doc.text(code);
                self.doc.fresh_line();
                self.doc.close("programlisting");
                self.doc.flush_end();
            }
            Block::RawBlock(format, markup) => {
                if format.eq_ignore_ascii_case("docbook")
                    || format.eq_ignore_ascii_case("html") && self.version == DocBookVersion::V4
                {
                    self.doc.raw(markup);
                }
            }
            Block::BulletList(items) => {
                let mut attributes = Vec::new();
                if is_tight(items) {
                    attributes.push(attribute("spacing", "compact"));
                }
                self.list("itemizedlist", &attributes, items)?;
            }
            Block::OrderedList(style, items) => {
                if !items.is_empty() {
                    let attributes = ordered_list_attributes(style, is_tight(items));
                    self.list("orderedlist", &attributes, items)?;
                }
            }
            Block::DefinitionList(items) => self.definition_list(items)?,
            Block::Figure(attr, caption, body) => self.figure(attr, caption, body)?,
            Block::Table(table) => self.table(table)?,
        }
        self.doc.fresh_line();
        Ok(())
    }

    fn section(&mut self, block: &Block) -> Result<(), FormatError> {
        let Some((section, depth, attr, title, content)) = section_parts(block) else {
            return Ok(());
        };
        let tag = match (depth, self.version) {
            (..=-1, _) => "part".to_owned(),
            (0, _) => "chapter".to_owned(),
            (1..=5, DocBookVersion::V4) => format!("sect{depth}"),
            (1..=5, DocBookVersion::V5) => "section".to_owned(),
            _ => "simplesect".to_owned(),
        };
        let mut attributes = Vec::new();
        if !self.standalone && self.version == DocBookVersion::V5 && depth == self.division.depth(1)
        {
            attributes.extend(NAMESPACES.map(|(name, value)| attribute(name, value)));
        }
        attributes.extend(self.id_attribute(&section.identifier));
        let roles: Vec<_> = attr
            .classes
            .iter()
            .filter(|class| *class == "unnumbered")
            .chain(
                section
                    .key_values
                    .iter()
                    .filter(|(name, _)| name == "role")
                    .map(|(_, role)| role),
            )
            .map(String::as_str)
            .collect();
        if !roles.is_empty() {
            attributes.push(attribute("role", roles.join(" ")));
        }
        attributes.extend(
            section
                .key_values
                .iter()
                .filter(|(name, value)| match (name.as_str(), self.version) {
                    ("dir", DocBookVersion::V5) => {
                        matches!(value.as_str(), "ltr" | "rtl" | "lro" | "rlo")
                    }
                    _ => section_attribute(name, self.version),
                })
                .cloned(),
        );
        self.doc.open_block(&tag, &attributes);
        self.doc.open("title", &[]);
        self.inlines(title);
        self.doc.close("title");
        if content.is_empty() {
            self.block(&Block::Para(Vec::new()))?;
        } else {
            self.blocks(content)?;
        }
        self.doc.close_block(&tag);
        Ok(())
    }

    fn division(&mut self, attr: &Attr, children: &[Block]) -> Result<(), FormatError> {
        let attributes = self.id_attribute(&attr.identifier);
        let admonition = attr
            .classes
            .first()
            .filter(|class| {
                matches!(
                    class.as_str(),
                    "caution" | "danger" | "important" | "note" | "tip" | "warning"
                )
            })
            .cloned();
        if let Some(tag) = admonition {
            self.doc.open_block(&tag, &attributes);
            let mut children = children;
            if let Some((Block::Div(title, content), rest)) = children.split_first()
                && title.classes == ["title"]
            {
                self.doc.open("title", &[]);
                match content.as_slice() {
                    [Block::Plain(inlines) | Block::Para(inlines)] => self.inlines(inlines),
                    content => self.unbroken_blocks(content)?,
                }
                self.doc.close("title");
                children = rest;
            }
            self.paragraphs(children)?;
            self.doc.close_block(&tag);
        } else if let [Block::Para(inlines)] = children {
            self.paragraph(&attributes, inlines);
        } else {
            if !attributes.is_empty() {
                self.doc.empty("anchor", &attributes);
            }
            self.paragraphs(children)?;
        }
        Ok(())
    }

    /// Blocks that start and end inside a line of markup.
    fn unbroken_blocks(&mut self, blocks: &[Block]) -> Result<(), FormatError> {
        let mut nested = Self {
            doc: self.doc.nested(),
            ..*self
        };
        nested.blocks(blocks)?;
        self.doc.append(nested.doc);
        Ok(())
    }

    fn list(
        &mut self,
        tag: &str,
        attributes: &[(String, String)],
        items: &[Vec<Block>],
    ) -> Result<(), FormatError> {
        self.doc.open_block(tag, attributes);
        for item in items {
            self.list_item(item)?;
        }
        self.doc.close_block(tag);
        Ok(())
    }

    fn list_item(&mut self, blocks: &[Block]) -> Result<(), FormatError> {
        self.doc.fresh_line();
        self.doc.open_block("listitem", &[]);
        self.paragraphs(blocks)?;
        self.doc.close_block("listitem");
        self.doc.fresh_line();
        Ok(())
    }

    fn definition_list(
        &mut self,
        items: &[(Vec<Inline>, Vec<Vec<Block>>)],
    ) -> Result<(), FormatError> {
        let mut attributes = Vec::new();
        if is_tight(items.iter().flat_map(|(_, definitions)| definitions)) {
            attributes.push(attribute("spacing", "compact"));
        }
        self.doc.open_block("variablelist", &attributes);
        for (term, definitions) in items {
            self.doc.fresh_line();
            self.doc.open_block("varlistentry", &[]);
            self.doc.open_block("term", &[]);
            self.inlines(term);
            self.doc.close_block("term");
            self.list_item(&definitions.concat())?;
            self.doc.close_block("varlistentry");
        }
        self.doc.close_block("variablelist");
        Ok(())
    }

    fn figure(
        &mut self,
        attr: &Attr,
        caption: &Caption,
        body: &[Block],
    ) -> Result<(), FormatError> {
        let mut has_formal_block = false;
        visit_blocks(body, &mut |block| {
            has_formal_block |= matches!(block, Block::Table(_) | Block::Figure(..));
        });
        if has_formal_block {
            return self.division(attr, &[body, &caption.long].concat());
        }
        let is_lone_image = |block: &Block| {
            matches!(block, Block::Plain(inlines)
                if matches!(inlines.as_slice(), [Inline::Image(..)]))
        };
        if body.is_empty() || self.version == DocBookVersion::V4 && !body.iter().any(is_lone_image)
        {
            return Ok(());
        }
        self.doc.open_block("figure", &[]);
        self.doc.open("title", &[]);
        self.inlines(&blocks_to_inlines(&caption.long));
        self.doc.close("title");
        self.doc.fresh_line();
        // Pandoc writes the whole body again for each block that is not a
        // lone image, except in DocBook 4, where such blocks have no place.
        let mut whole_body: Option<XmlDoc> = None;
        for block in body {
            if let Block::Plain(inlines) = block
                && let [Inline::Image(attr, alternate, target)] = inlines.as_slice()
            {
                self.doc.open_block("mediaobject", &[]);
                self.image_object(attr, &target.url, "");
                // Raw text of another format and empty spans write nothing,
                // so a description of only those is left out as a whole.
                let mut description = Self {
                    doc: self.doc.nested(),
                    ..*self
                };
                description.inlines(alternate);
                if description.doc.token_count() > 0 {
                    self.doc.fresh_line();
                    self.doc.open("textobject", &[]);
                    self.doc.open("phrase", &[]);
                    self.doc.append(description.doc);
                    self.doc.close("phrase");
                    self.doc.close("textobject");
                }
                self.doc.close_block("mediaobject");
                continue;
            }
            if self.version == DocBookVersion::V4 {
                continue;
            }
            if whole_body.is_none() {
                let mut nested = Self {
                    doc: self.doc.nested(),
                    ..*self
                };
                nested.blocks(body)?;
                whole_body = Some(nested.doc);
            }
            if let Some(rendered) = &whole_body {
                if self.doc.token_count() + rendered.token_count() > MAX_TOKENS {
                    return Err(error("output exceeds the size limit"));
                }
                self.doc.append(rendered.clone());
            }
        }
        self.doc.close_block("figure");
        Ok(())
    }

    fn table(&mut self, table: &Table) -> Result<(), FormatError> {
        let caption = blocks_to_inlines(&table.caption.long);
        let tag = if caption.is_empty() {
            "informaltable"
        } else {
            "table"
        };
        self.doc.open_block(tag, &[]);
        if !caption.is_empty() {
            self.doc.open("title", &[]);
            self.inlines(&caption);
            self.doc.close("title");
            self.doc.fresh_line();
        }
        self.doc.open_block(
            "tgroup",
            &[attribute("cols", table.columns.len().to_string())],
        );
        for column in &table.columns {
            let mut attributes = Vec::new();
            if let Some(width) = column.width.filter(|width| *width != 0.0) {
                attributes.push(attribute(
                    "colwidth",
                    format!("{:.0}*", (width * 100.0).trunc()),
                ));
            }
            attributes.push(attribute(
                "align",
                match column.alignment {
                    Alignment::Default | Alignment::Left => "left",
                    Alignment::Right => "right",
                    Alignment::Center => "center",
                },
            ));
            self.doc.fresh_line();
            self.doc.empty("colspec", &attributes);
        }
        self.doc.fresh_line();
        let rows = simple_table(table).map_err(error)?;
        if let Some(header) = &rows.header
            && header.iter().any(|cell| !cell.is_empty())
        {
            self.doc.open_block("thead", &[]);
            self.table_row(header)?;
            self.doc.close_block("thead");
            self.doc.fresh_line();
        }
        self.doc.open_block("tbody", &[]);
        for row in &rows.rows {
            self.table_row(row)?;
        }
        self.doc.close_block("tbody");
        self.doc.close_block("tgroup");
        self.doc.close_block(tag);
        Ok(())
    }

    fn table_row(&mut self, cells: &[&[Block]]) -> Result<(), FormatError> {
        self.doc.fresh_line();
        self.doc.open_block("row", &[]);
        for cell in cells {
            self.doc.fresh_line();
            self.doc.open_block("entry", &[]);
            if !matches!(cell, [Block::Plain(inlines)] if matches!(inlines.as_slice(), [Inline::LineBreak]))
            {
                self.blocks(cell)?;
            }
            self.doc.close_block("entry");
        }
        self.doc.close_block("row");
        Ok(())
    }

    fn image_object(&mut self, attr: &Attr, url: &str, title: &str) {
        self.doc.open_block("imageobject", &[]);
        if !title.is_empty() {
            self.doc.open_block("objectinfo", &[]);
            self.doc.open("title", &[]);
            self.doc.text(title);
            self.doc.close("title");
            self.doc.close_block("objectinfo");
            self.doc.fresh_line();
        }
        let mut attributes = vec![attribute("fileref", image_address(url))];
        attributes.extend(self.id_and_role(attr));
        for (name, output) in [("width", "width"), ("height", "depth")] {
            attributes.extend(dimension(attr, name).map(|value| attribute(output, value)));
        }
        self.doc.empty("imagedata", &attributes);
        self.doc.close_block("imageobject");
    }

    fn inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            self.inline(inline);
        }
    }

    fn element(&mut self, tag: &str, attributes: &[(String, String)], children: &[Inline]) {
        self.doc.open(tag, attributes);
        self.inlines(children);
        self.doc.close(tag);
    }

    fn emphasis(&mut self, role: &str, children: &[Inline]) {
        self.element("emphasis", &[attribute("role", role)], children);
    }

    fn inline(&mut self, inline: &Inline) {
        match inline {
            Inline::Str(text) => self.doc.text(text),
            Inline::Space => self.doc.space(),
            // DocBook output never keeps the line breaks of the source.
            Inline::SoftBreak => self.doc.space(),
            Inline::LineBreak => self.doc.newline(),
            Inline::Emph(children) => self.element("emphasis", &[], children),
            Inline::Strong(children) => self.emphasis("strong", children),
            Inline::Strikeout(children) => self.emphasis("strikethrough", children),
            Inline::SmallCaps(children) => self.emphasis("smallcaps", children),
            Inline::Underline(children) => self.emphasis("underline", children),
            Inline::Superscript(children) => self.element("superscript", &[], children),
            Inline::Subscript(children) => self.element("subscript", &[], children),
            Inline::Quoted(_, children) => self.element("quote", &[], children),
            Inline::Cite(_, children) => self.inlines(children),
            Inline::Span(attr, children) => {
                if !attr.identifier.is_empty() {
                    let attributes = self.id_attribute(&attr.identifier);
                    self.doc.empty("anchor", &attributes);
                }
                self.inlines(children);
            }
            Inline::Code(_, text) => {
                self.doc.open("literal", &[]);
                self.doc.text(text);
                self.doc.close("literal");
            }
            Inline::Math(kind, source) => self.math(*kind, source),
            Inline::RawInline(format, markup) => {
                if format.eq_ignore_ascii_case("docbook") || format.eq_ignore_ascii_case("html") {
                    self.doc.raw(markup);
                }
            }
            Inline::Link(attr, label, target) => self.link(attr, label, target),
            Inline::Image(attr, alternate, target) => {
                self.doc.open_block("inlinemediaobject", &[]);
                self.image_object(attr, &target.url, &target.title);
                if !alternate.is_empty() {
                    self.doc.fresh_line();
                    self.doc.open_block("textobject", &[]);
                    self.doc.open("phrase", &[]);
                    self.doc
                        .raw(&escape(&text_of(alternate)).replace("&quot;", "\""));
                    self.doc.close("phrase");
                    self.doc.close_block("textobject");
                }
                self.doc.close_block("inlinemediaobject");
            }
            Inline::Note(blocks) => {
                self.doc.open_block("footnote", &[]);
                // Block errors are size limits, which the next block reports.
                let _ = self.blocks(blocks);
                self.doc.close_block("footnote");
            }
        }
    }

    fn math(&mut self, kind: MathType, source: &str) {
        let (tag, delimiter) = match kind {
            MathType::InlineMath => ("inlineequation", "$"),
            MathType::DisplayMath => ("informalequation", "$$"),
        };
        let converted = if self.mathml {
            crate::xml_doc::prefixed_mathml(source, kind, true).map(|mathml| {
                self.doc.open(tag, &[]);
                self.doc.raw(&format!("<mml:math>{mathml}</mml:math>"));
                self.doc.close(tag);
            })
        } else {
            crate::texmath::tex_to_inlines(source).map(|inlines| self.inlines(&inlines))
        };
        if let Err(reason) = converted {
            self.unconverted_math.record(source, reason);
            self.doc.text(&format!("{delimiter}{source}{delimiter}"));
        }
    }

    fn link(&mut self, attr: &Attr, label: &[Inline], target: &Target) {
        if let Some((address, labelled)) = email_link(label, &target.url) {
            let email = format!("<email>{}</email>", escape(address));
            if labelled {
                self.doc.raw(&email);
            } else {
                self.inlines(label);
                self.doc.space();
                self.doc.raw(&format!("({email})"));
            }
            return;
        }
        let (tag, address) = match (target.url.strip_prefix('#'), self.version) {
            // Without a text of its own, the reference takes the target's.
            (Some(fragment), _) => (
                if label.is_empty() { "xref" } else { "link" },
                attribute("linkend", self.prefixed_id(fragment)),
            ),
            (None, DocBookVersion::V4) => ("ulink", attribute("url", target.url.as_str())),
            (None, DocBookVersion::V5) => ("link", attribute("xlink:href", target.url.as_str())),
        };
        let mut attributes = vec![address];
        attributes.extend(self.id_and_role(attr));
        self.element(tag, &attributes, label);
    }
}

/// Heading attributes that DocBook sections have too.
fn section_attribute(name: &str, version: DocBookVersion) -> bool {
    match version {
        DocBookVersion::V4 => matches!(
            name,
            "label"
                | "status"
                | "remap"
                | "xreflabel"
                | "arch"
                | "condition"
                | "conformance"
                | "os"
                | "revision"
                | "security"
                | "vendor"
                | "lang"
        ),
        DocBookVersion::V5 => matches!(
            name,
            "label"
                | "status"
                | "annotations"
                | "remap"
                | "version"
                | "xml:base"
                | "xml:lang"
                | "xreflabel"
                | "linkend"
                | "linkends"
                | "xlink:href"
                | "xlink:title"
                | "xlink:role"
                | "xlink:arcrole"
                | "xlink:show"
                | "xlink:actuate"
                | "xlink:type"
                | "xlink:label"
                | "xlink:from"
                | "xlink:to"
        ),
    }
}

fn ordered_list_attributes(style: &ListAttributes, tight: bool) -> Attributes {
    let numeration = match style.style {
        ListNumberStyle::DefaultStyle => None,
        ListNumberStyle::Decimal | ListNumberStyle::Example => Some("arabic"),
        ListNumberStyle::LowerAlpha => Some("loweralpha"),
        ListNumberStyle::UpperAlpha => Some("upperalpha"),
        ListNumberStyle::LowerRoman => Some("lowerroman"),
        ListNumberStyle::UpperRoman => Some("upperroman"),
    };
    let mut attributes: Attributes = numeration
        .map(|numeration| attribute("numeration", numeration))
        .into_iter()
        .collect();
    if tight {
        attributes.push(attribute("spacing", "compact"));
    }
    if style.start != 1 {
        attributes.push(attribute("startingnumber", style.start.to_string()));
    }
    attributes
}

fn has_line_break(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::LineBreak => true,
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Quoted(_, children)
        | Inline::Cite(_, children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _)
        | Inline::Span(_, children) => has_line_break(children),
        _ => false,
    })
}
