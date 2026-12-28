//! TEI Simple output writer.

use crate::highlight::CustomSyntaxDefinition;
use crate::layout::Doc;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, TopLevelDivision, Writer};
use crate::template::{self, FragmentWriter};
use crate::xml_doc::{
    Attributes, XmlDoc, attribute, code_language, dimension, email_link, image_address,
    into_sections, section_depth, section_parts, sections, shallowest_heading, simple_table,
    uses_mathml, xml_id,
};
use folio_core::model::{Attr, Block, Document, Inline, ListNumberStyle, MathType, Table, Target};
use folio_core::resource::ConversionContext;

pub struct TeiWriter;

impl Writer for TeiWriter {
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
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut tei = Tei {
            doc: XmlDoc::new(options),
            division: options
                .top_level_division
                .unwrap_or(TopLevelDivision::Default),
            shallowest: shallowest_heading(&document),
            identifier_prefix: &options.identifier_prefix,
            definitions: &options.syntax_definition,
        };
        let variables = template::begin(&document, options, &mut tei)?;
        let blocks = std::mem::take(&mut document.blocks);
        tei.blocks(&into_sections(blocks).map_err(error)?)?;
        let output = if let Some(mut variables) = variables {
            variables.define("mathml", uses_mathml(options));
            template::fill("tei", options, variables, tei.doc.into_doc())?
        } else {
            tei.doc.render()
        };
        sink.write_main(output.as_bytes())
            .map_err(|e| error(format!("failed writing output: {e}")))
    }
}

fn error(message: impl Into<String>) -> FormatError {
    FormatError::new("tei", message)
}

struct Tei<'a> {
    doc: XmlDoc,
    division: TopLevelDivision,
    shallowest: i64,
    identifier_prefix: &'a str,
    definitions: &'a [CustomSyntaxDefinition],
}

impl FragmentWriter for Tei<'_> {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let empty = self.doc.nested();
        let outer = std::mem::replace(&mut self.doc, empty);
        Tei::inlines(self, inlines);
        Ok(std::mem::replace(&mut self.doc, outer).into_doc())
    }

    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        // Each value has headings of its own.
        let shallowest = shallowest_heading(&Document {
            blocks: blocks.to_vec(),
            ..Document::empty()
        });
        let shallowest = std::mem::replace(&mut self.shallowest, shallowest);
        let blocks = &sections(blocks).map_err(error)?;
        let empty = self.doc.nested();
        let outer = std::mem::replace(&mut self.doc, empty);
        let result = Tei::blocks(self, blocks);
        self.shallowest = shallowest;
        let content = std::mem::replace(&mut self.doc, outer);
        result.map(|()| content.into_doc())
    }
}

impl Tei<'_> {
    fn blocks(&mut self, blocks: &[Block]) -> Result<(), FormatError> {
        for block in blocks {
            self.doc.fresh_line();
            self.block(block)?;
            self.doc.fresh_line();
        }
        Ok(())
    }

    /// Blocks whose first and last lines are shared with the markup around.
    fn unbroken_blocks(&mut self, blocks: &[Block]) -> Result<(), FormatError> {
        let mut nested = Self {
            doc: self.doc.nested(),
            ..*self
        };
        nested.blocks(blocks)?;
        self.doc.append(nested.doc);
        Ok(())
    }

    fn paragraph(&mut self, identifier: &str, inlines: &[Inline]) {
        self.element("p", &self.id_attribute(identifier), inlines);
    }

    fn block(&mut self, block: &Block) -> Result<(), FormatError> {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => self.paragraph("", inlines),
            Block::LineBlock(lines) => self.paragraph("", &lines.join(&Inline::LineBreak)),
            // Only headings that open a section are written.
            Block::Header(..) => {}
            Block::Div(attr, children) => {
                if section_parts(block).is_some() {
                    self.section(block)?;
                } else if let [Block::Para(inlines)] = children.as_slice() {
                    self.paragraph(&attr.identifier, inlines);
                } else {
                    self.blocks(children)?;
                }
            }
            Block::BlockQuote(children) => {
                self.doc.open_block("quote", &[]);
                self.blocks(children)?;
                self.doc.close_block("quote");
            }
            Block::CodeBlock(attr, code) => {
                let language = code_language(attr, self.definitions).unwrap_or_default();
                self.doc.raw(&format!("<ab type='codeblock {language}'>"));
                self.doc.fresh_line();
                self.doc.flush_start();
                self.doc.text(code);
                self.doc.fresh_line();
                self.doc.close("ab");
                self.doc.flush_end();
            }
            Block::HorizontalRule => self.doc.empty(
                "milestone",
                &[
                    attribute("unit", "undefined"),
                    attribute("type", "separator"),
                    attribute("rend", "line"),
                ],
            ),
            Block::RawBlock(format, markup) => {
                if format.eq_ignore_ascii_case("tei") {
                    self.doc.raw(markup);
                }
            }
            Block::BulletList(items) => self.list(Some("unordered"), items, 1)?,
            Block::OrderedList(style, items) => {
                let kind = match style.style {
                    ListNumberStyle::DefaultStyle => None,
                    ListNumberStyle::Example | ListNumberStyle::Decimal => Some("ordered:arabic"),
                    ListNumberStyle::LowerAlpha => Some("ordered:loweralpha"),
                    ListNumberStyle::UpperAlpha => Some("ordered:upperalpha"),
                    ListNumberStyle::LowerRoman => Some("ordered:lowerroman"),
                    ListNumberStyle::UpperRoman => Some("ordered:upperroman"),
                };
                if !items.is_empty() {
                    self.list(kind, items, style.start)?;
                }
            }
            Block::DefinitionList(items) => {
                self.doc
                    .open_block("list", &[attribute("type", "definition")]);
                for (term, definitions) in items {
                    self.doc.fresh_line();
                    self.doc.open_block("label", &[]);
                    self.inlines(term);
                    self.doc.close_block("label");
                    self.item(&[], &definitions.concat())?;
                }
                self.doc.close_block("list");
            }
            Block::Figure(attr, caption, content) => {
                // TEI attaches a figure id to an uncaptioned, single-paragraph figure.
                if caption.long.is_empty()
                    && let [Block::Para(inlines)] = content.as_slice()
                {
                    self.paragraph(&attr.identifier, inlines);
                } else {
                    self.blocks(content)?;
                }
                self.blocks(&caption.long)?;
            }
            Block::Table(table) => self.table(table)?,
        }
        Ok(())
    }

    fn section(&mut self, block: &Block) -> Result<(), FormatError> {
        let Some((section, level, _, title, content)) = section_parts(block) else {
            return Ok(());
        };
        let kind = match section_depth(level, self.shallowest, self.division) {
            ..=-1 => "part".to_owned(),
            0 => "chapter".to_owned(),
            depth @ 1..=5 => format!("level{depth}"),
            _ => "section".to_owned(),
        };
        let mut attributes = vec![attribute("type", kind)];
        attributes.extend(self.id_attribute(&section.identifier));
        self.doc.open_block("div", &attributes);
        self.element("head", &[], title);
        if content.is_empty() {
            self.blocks(&[Block::Para(Vec::new())])?;
        } else {
            self.blocks(content)?;
        }
        self.doc.close_block("div");
        Ok(())
    }

    fn list(
        &mut self,
        kind: Option<&str>,
        items: &[Vec<Block>],
        start: i64,
    ) -> Result<(), FormatError> {
        let attributes: Attributes = kind
            .map(|kind| attribute("type", kind))
            .into_iter()
            .collect();
        self.doc.open_block("list", &attributes);
        for (index, item) in items.iter().enumerate() {
            let mut attributes = Vec::new();
            if index == 0 && start != 1 {
                attributes.push(attribute("n", start.to_string()));
            }
            self.item(&attributes, item)?;
        }
        self.doc.close_block("list");
        Ok(())
    }

    fn item(
        &mut self,
        attributes: &[(String, String)],
        blocks: &[Block],
    ) -> Result<(), FormatError> {
        self.doc.fresh_line();
        self.doc.open_block("item", attributes);
        self.blocks(blocks)?;
        self.doc.close_block("item");
        self.doc.fresh_line();
        Ok(())
    }

    fn table(&mut self, table: &Table) -> Result<(), FormatError> {
        let rows = simple_table(table).map_err(error)?;
        self.doc.open_block("table", &[]);
        if let Some(header) = &rows.header
            && !header.is_empty()
        {
            self.row(&[attribute("role", "label")], header)?;
        }
        for row in &rows.rows {
            self.row(&[], row)?;
        }
        self.doc.close_block("table");
        Ok(())
    }

    fn row(
        &mut self,
        attributes: &[(String, String)],
        cells: &[&[Block]],
    ) -> Result<(), FormatError> {
        self.doc.fresh_line();
        self.doc.open_block("row", attributes);
        for cell in cells {
            self.doc.fresh_line();
            self.doc.open("cell", &[]);
            self.unbroken_blocks(cell)?;
            self.doc.close("cell");
        }
        self.doc.close_block("row");
        Ok(())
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

    fn highlight(&mut self, rendition: &str, children: &[Inline]) {
        let attributes = [attribute("rendition", format!("simple:{rendition}"))];
        self.element("hi", &attributes, children);
    }

    fn inline(&mut self, inline: &Inline) {
        match inline {
            Inline::Str(text) => self.doc.text(text),
            Inline::Space | Inline::SoftBreak => self.doc.space(),
            Inline::LineBreak => self.doc.empty("lb", &[]),
            Inline::Emph(children) => self.highlight("italic", children),
            Inline::Underline(children) => self.highlight("underline", children),
            Inline::Strong(children) => self.highlight("bold", children),
            Inline::Strikeout(children) => self.highlight("strikethrough", children),
            Inline::Superscript(children) => self.highlight("superscript", children),
            Inline::Subscript(children) => self.highlight("subscript", children),
            Inline::SmallCaps(children) => self.highlight("smallcaps", children),
            Inline::Quoted(_, children) => self.element("quote", &[], children),
            Inline::Span(_, children) | Inline::Cite(_, children) => self.inlines(children),
            Inline::Code(_, text) => {
                self.doc.open("seg", &[attribute("type", "code")]);
                self.doc.text(text);
                self.doc.close("seg");
            }
            // Pandoc writes TeX source as it is, without escaping markup.
            Inline::Math(kind, source) => {
                let formula = format!("<formula notation=\"TeX\">{source}</formula>");
                if *kind == MathType::DisplayMath {
                    self.doc.open_block("figure", &[attribute("type", "math")]);
                    self.doc.raw(&formula);
                    self.doc.close_block("figure");
                } else {
                    self.doc.raw(&formula);
                }
            }
            Inline::RawInline(format, markup) => {
                if format.eq_ignore_ascii_case("tei") {
                    self.doc.raw(markup);
                }
            }
            Inline::Link(attr, label, target) => self.link(attr, label, target),
            Inline::Image(attr, alternate, target) => self.image(attr, alternate, target),
            Inline::Note(blocks) => {
                self.doc.open_block("note", &[]);
                // Block errors are table limits, which the table reports when
                // it is written at block level.
                let _ = self.blocks(blocks);
                self.doc.close_block("note");
            }
        }
    }

    fn link(&mut self, attr: &Attr, label: &[Inline], target: &Target) {
        if let Some((address, labelled)) = email_link(label, &target.url) {
            if labelled {
                self.doc.text(address);
            } else {
                self.inlines(label);
                if !label
                    .iter()
                    .all(|inline| matches!(inline, Inline::Str(text) if text.is_empty()))
                {
                    self.doc.space();
                }
                self.doc.text(&format!("({address})"));
            }
            return;
        }
        let url = match target.url.strip_prefix('#') {
            Some(fragment) => format!("#{}{}", self.identifier_prefix, xml_id(fragment)),
            None => target.url.clone(),
        };
        let mut attributes = vec![attribute("target", url)];
        attributes.extend(self.id_attribute(&attr.identifier));
        self.element("ref", &attributes, label);
    }

    fn image(&mut self, attr: &Attr, alternate: &[Inline], target: &Target) {
        self.doc.open_block("figure", &[]);
        if !alternate.is_empty() {
            self.element("head", &[], alternate);
            self.doc.fresh_line();
        }
        let mut attributes = vec![attribute("url", image_address(&target.url))];
        attributes.extend(self.id_attribute(&attr.identifier));
        for name in ["width", "height"] {
            attributes.extend(dimension(attr, name).map(|value| attribute(name, value)));
        }
        self.doc.empty("graphic", &attributes);
        if !target.title.is_empty() {
            self.doc.fresh_line();
            self.doc.open("figDesc", &[]);
            self.doc.text(&target.title);
            self.doc.close("figDesc");
        }
        self.doc.close_block("figure");
    }

    fn id_attribute(&self, identifier: &str) -> Attributes {
        if identifier.is_empty() {
            Vec::new()
        } else {
            let identifier = format!("{}{}", self.identifier_prefix, xml_id(identifier));
            vec![attribute("xml:id", identifier)]
        }
    }
}
