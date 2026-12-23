//! JATS article output for the three tag sets.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::xml_doc::{
    Attributes, GridCell, XmlDoc, attribute, code_language, email_link, grid_rows, key_value,
    list_marker, prefixed_mathml, quotation_marks, rows_are_empty, section_parts, sections,
    text_of,
};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Document, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, MathType, MetaValue, Row, Table, Target,
};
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
        let mut jats = Jats {
            doc: XmlDoc::new(options),
            profile: self.profile,
            number_sections: options.number_sections,
            notes: Vec::new(),
            identifier_prefix: &options.identifier_prefix,
        };
        if options.standalone {
            jats.front_matter(document)?;
        }
        let mut body = sections(&document.blocks).map_err(error)?;
        let references = take_references(&mut body);
        jats.blocks(&body)?;
        if options.standalone {
            jats.doc.fresh_line();
            if body.is_empty() {
                jats.doc.raw("\n");
            }
            jats.back_matter(references)?;
        }
        sink.write_main(jats.doc.render().as_bytes())
            .map_err(|e| error(e.to_string()))
    }
}

fn error(message: impl Into<String>) -> FormatError {
    FormatError::new("jats", message)
}

/// The reference list for the back matter.
struct References {
    title: Vec<Inline>,
    block: Block,
}

fn is_references(block: &Block) -> bool {
    matches!(block, Block::Div(attr, _) if attr.identifier == "refs")
}

/// Take the first reference list out of the body, at the top level or directly
/// inside a top-level section, which then ends there. A heading right before
/// the list becomes its title.
fn take_references(body: &mut Vec<Block>) -> Option<References> {
    for index in 0..body.len() {
        if is_references(&body[index]) {
            return Some(References {
                title: Vec::new(),
                block: body.remove(index),
            });
        }
        if section_parts(&body[index]).is_none() {
            continue;
        }
        let Block::Div(_, children) = &mut body[index] else {
            continue;
        };
        let Some(position) = children.iter().position(is_references) else {
            continue;
        };
        let block = children.remove(position);
        let rest = children.split_off(position);
        let mut title = Vec::new();
        if position == 1
            && let Some(Block::Header(_, _, inlines)) = children.pop()
        {
            title = inlines;
            body.splice(index..=index, rest);
        } else {
            body.splice(index + 1..index + 1, rest);
        }
        return Some(References { title, block });
    }
    None
}

/// Which child blocks of an element have to be wrapped in a paragraph.
type NeedsWrapper = fn(&Block) -> bool;

struct Jats<'a> {
    doc: XmlDoc,
    profile: JatsProfile,
    number_sections: bool,
    /// Rendered footnotes, for the tag sets that keep them in the back matter.
    notes: Vec<XmlDoc>,
    identifier_prefix: &'a str,
}

impl Jats<'_> {
    fn blocks(&mut self, blocks: &[Block]) -> Result<(), FormatError> {
        self.wrapped_blocks(blocks, |_| false)
    }

    fn wrapped_blocks(
        &mut self,
        blocks: &[Block],
        needs_wrapper: NeedsWrapper,
    ) -> Result<(), FormatError> {
        for block in blocks {
            self.doc.fresh_line();
            if needs_wrapper(block) {
                self.doc
                    .open_block("p", &[attribute("specific-use", "wrapper")]);
                self.block(block)?;
                self.doc.close_block("p");
            } else {
                self.block(block)?;
            }
            self.doc.fresh_line();
        }
        Ok(())
    }

    /// Blocks whose first and last lines are shared with the markup around.
    fn unbroken_blocks(
        &mut self,
        blocks: &[Block],
        needs_wrapper: NeedsWrapper,
    ) -> Result<(), FormatError> {
        let empty = self.doc.nested();
        let outer = std::mem::replace(&mut self.doc, empty);
        let result = self.wrapped_blocks(blocks, needs_wrapper);
        let inner = std::mem::replace(&mut self.doc, outer);
        self.doc.append(inner);
        result
    }

    fn paragraph(&mut self, inlines: &[Inline]) {
        self.element("p", &[], inlines);
    }

    fn block(&mut self, block: &Block) -> Result<(), FormatError> {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                if let [Inline::Image(attr, alternate, target)] = inlines.as_slice() {
                    self.graphic("graphic", attr, alternate, target);
                } else {
                    self.paragraph(inlines);
                }
            }
            Block::LineBlock(lines) => {
                self.doc.open("p", &[]);
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        self.doc.fresh_line();
                    }
                    self.inlines(line);
                }
                self.doc.close("p");
            }
            // A heading that does not open a section keeps only its title.
            Block::Header(_, _, title) => self.element("title", &[], title),
            Block::Div(attr, children) => {
                if section_parts(block).is_some() {
                    self.section(block)?;
                } else {
                    self.division(attr, children)?;
                }
            }
            Block::BlockQuote(children) => {
                self.doc.open_block("disp-quote", &[]);
                let needs_wrapper: NeedsWrapper = if self.profile == JatsProfile::ArticleAuthoring {
                    |block| !matches!(block, Block::Plain(_) | Block::Para(_))
                } else {
                    |block| matches!(block, Block::Header(..) | Block::HorizontalRule)
                };
                self.wrapped_blocks(children, needs_wrapper)?;
                self.doc.close_block("disp-quote");
            }
            Block::CodeBlock(attr, code) => {
                let attributes = code_attributes(self.identifier_prefix, attr);
                let tag = if code_language(attr).is_some() {
                    "code"
                } else {
                    "preformat"
                };
                self.doc.open(tag, &attributes);
                self.doc.verbatim(&crate::xml_doc::escape(code));
                self.doc.close(tag);
            }
            Block::RawBlock(format, markup) => {
                if format == "jats" {
                    self.doc.raw(markup);
                }
            }
            Block::HorizontalRule => {}
            Block::BulletList(items) => {
                if !items.is_empty() {
                    self.list("bullet", None, items)?;
                }
            }
            Block::OrderedList(style, items) => {
                if !items.is_empty() {
                    self.ordered_list(style, items)?;
                }
            }
            Block::DefinitionList(items) => {
                self.doc.open_block("def-list", &[]);
                for (term, definitions) in items {
                    self.doc.fresh_line();
                    self.doc.open_block("def-item", &[]);
                    self.element("term", &[], term);
                    self.doc.fresh_line();
                    self.doc.open_block("def", &[]);
                    self.wrapped_blocks(&demoted(&definitions.concat()), |block| {
                        !matches!(block, Block::Plain(_) | Block::Para(_))
                    })?;
                    self.doc.close_block("def");
                    self.doc.close_block("def-item");
                }
                self.doc.close_block("def-list");
            }
            Block::Figure(attr, caption, body) => self.figure(attr, caption, body)?,
            Block::Table(table) => self.table(table)?,
        }
        Ok(())
    }

    fn section(&mut self, block: &Block) -> Result<(), FormatError> {
        let Some((section, _, attr, title, content)) = section_parts(block) else {
            return Ok(());
        };
        let mut attributes = id_attribute(self.identifier_prefix, section);
        attributes.extend(known_attributes(attr, &["sec-type", "specific-use"]));
        self.doc.open_block("sec", &attributes);
        if self.number_sections
            && let Some(number) = crate::passes::section_number(attr)
        {
            self.doc.open("label", &[]);
            self.doc.text(number);
            self.doc.close("label");
            self.doc.fresh_line();
        }
        self.element("title", &[], title);
        self.blocks(content)?;
        self.doc.close_block("sec");
        Ok(())
    }

    fn division(&mut self, attr: &Attr, children: &[Block]) -> Result<(), FormatError> {
        if attr.identifier == "refs" {
            self.doc.open_block("ref-list", &[]);
            self.blocks(children)?;
            self.doc.close_block("ref-list");
            return Ok(());
        }
        if attr.identifier.starts_with("ref-")
            && let [Block::Para(inlines) | Block::Plain(inlines)] = children
        {
            self.doc
                .open_block("ref", &id_attribute(self.identifier_prefix, attr));
            self.element("mixed-citation", &[], inlines);
            self.doc.close_block("ref");
            return Ok(());
        }
        let mut attributes = id_attribute(self.identifier_prefix, attr);
        attributes.extend(key_value(attr, "lang").map(|language| attribute("xml:lang", language)));
        let named = matches!(attr.classes.as_slice(), [name]
            if matches!(name.as_str(), "fig" | "caption" | "table-wrap"));
        let content = ["specific-use", "content-type"];
        let placement = ["orientation", "position"];
        if named {
            attributes.extend(known_attributes(attr, &[content, placement].concat()));
        } else {
            attributes.extend(known_attributes(attr, &content));
            attributes.extend(known_attributes(attr, &placement));
        }
        let tag = if named {
            attr.classes.concat()
        } else if attributes.is_empty() {
            return self.blocks(children);
        } else if children
            .iter()
            .all(|child| matches!(child, Block::Plain(_)))
        {
            "p".to_owned()
        } else {
            "boxed-text".to_owned()
        };
        self.doc.open_block(&tag, &attributes);
        self.blocks(children)?;
        self.doc.close_block(&tag);
        Ok(())
    }

    fn list(
        &mut self,
        kind: &str,
        labels: Option<&ListAttributes>,
        items: &[Vec<Block>],
    ) -> Result<(), FormatError> {
        self.doc.open_block("list", &[attribute("list-type", kind)]);
        for (index, item) in items.iter().enumerate() {
            self.doc.fresh_line();
            self.doc.open_block("list-item", &[]);
            if let Some(labels) = labels {
                self.doc
                    .element_text("label", &[], &list_marker(labels, index));
            }
            self.wrapped_blocks(&demoted(item), |block| {
                !matches!(
                    block,
                    Block::Plain(_)
                        | Block::Para(_)
                        | Block::BulletList(_)
                        | Block::OrderedList(..)
                        | Block::DefinitionList(_)
                )
            })?;
            self.doc.close_block("list-item");
        }
        self.doc.close_block("list");
        Ok(())
    }

    fn ordered_list(
        &mut self,
        style: &ListAttributes,
        items: &[Vec<Block>],
    ) -> Result<(), FormatError> {
        let kind = match style.style {
            _ if self.profile == JatsProfile::ArticleAuthoring => "order",
            ListNumberStyle::DefaultStyle | ListNumberStyle::Decimal | ListNumberStyle::Example => {
                "order"
            }
            ListNumberStyle::LowerAlpha => "alpha-lower",
            ListNumberStyle::UpperAlpha => "alpha-upper",
            ListNumberStyle::LowerRoman => "roman-lower",
            ListNumberStyle::UpperRoman => "roman-upper",
        };
        let implied = style.start == 1
            && matches!(
                style.delimiter,
                ListNumberDelimiter::DefaultDelim | ListNumberDelimiter::Period
            );
        self.list(kind, (!implied).then_some(style), items)
    }

    fn figure(
        &mut self,
        attr: &Attr,
        caption: &Caption,
        body: &[Block],
    ) -> Result<(), FormatError> {
        let mut attributes = id_attribute(self.identifier_prefix, attr);
        attributes.extend(known_attributes(
            attr,
            &["fig-type", "orientation", "position", "specific-use"],
        ));
        // Figures without other content form a group.
        if !body.is_empty() && body.iter().all(|block| matches!(block, Block::Figure(..))) {
            self.doc.open_block("fig-group", &attributes);
            self.figure_caption(caption)?;
            self.blocks(body)?;
            self.doc.close_block("fig-group");
            return Ok(());
        }
        self.doc.open_block("fig", &attributes);
        self.figure_caption(caption)?;
        // An alternate text that only repeats the caption is left out.
        let caption_text = text_of(&crate::xml_doc::blocks_to_inlines(&caption.long));
        let mut body = body.to_vec();
        for block in &mut body {
            if let Block::Plain(inlines) = block
                && let [Inline::Image(_, alternate, _)] = inlines.as_mut_slice()
                && text_of(alternate) == caption_text
            {
                alternate.clear();
            }
        }
        self.wrapped_blocks(&body, |block| match block {
            Block::Plain(inlines) => !matches!(inlines.as_slice(), [Inline::Image(..)]),
            Block::Para(_) | Block::CodeBlock(..) | Block::BlockQuote(_) | Block::Table(_) => false,
            _ => true,
        })?;
        self.doc.close_block("fig");
        Ok(())
    }

    fn figure_caption(&mut self, caption: &Caption) -> Result<(), FormatError> {
        if !caption.long.is_empty() {
            self.doc.open("caption", &[]);
            self.unbroken_blocks(&caption.long, |_| false)?;
            self.doc.close("caption");
        }
        Ok(())
    }

    fn table(&mut self, table: &Table) -> Result<(), FormatError> {
        self.doc.open_block("table-wrap", &[]);
        if !table.caption.long.is_empty() {
            self.doc.open_block("caption", &[]);
            self.wrapped_blocks(&table.caption.long, |block| {
                !matches!(block, Block::Plain(_) | Block::Para(_))
            })?;
            self.doc.close_block("caption");
            self.doc.fresh_line();
        }
        let mut attributes = id_attribute(self.identifier_prefix, &table.attr);
        attributes.extend(known_attributes(
            &table.attr,
            &[
                "border",
                "cellpadding",
                "cellspacing",
                "content-type",
                "frame",
                "rules",
                "specific-use",
                "style",
                "summary",
                "width",
            ],
        ));
        self.doc.open_block("table", &attributes);
        let width_of = |width: Option<f64>| width.filter(|width| *width != 0.0);
        if table
            .columns
            .iter()
            .any(|column| width_of(column.width).is_some())
        {
            self.doc.open_block("colgroup", &[]);
            for column in &table.columns {
                let width = width_of(column.width).map(|width| {
                    attribute("width", format!("{}%", (width * 100.0).round_ties_even()))
                });
                self.doc.fresh_line();
                self.doc.empty("col", width.as_slice());
            }
            self.doc.close_block("colgroup");
        }
        self.table_part(
            "thead",
            &table.head.attr,
            &[(&table.head.rows, true)],
            table,
            0,
        )?;
        self.table_part(
            "tfoot",
            &table.foot.attr,
            &[(&table.foot.rows, false)],
            table,
            0,
        )?;
        for body in &table.bodies {
            let row_heads = usize::try_from(body.row_head_columns).unwrap_or(0);
            self.table_part(
                "tbody",
                &body.attr,
                &[(&body.intermediate_head, true), (&body.body_rows, false)],
                table,
                row_heads,
            )?;
        }
        self.doc.close_block("table");
        self.doc.close_block("table-wrap");
        Ok(())
    }

    fn table_part(
        &mut self,
        tag: &str,
        attr: &Attr,
        groups: &[(&[Row], bool)],
        table: &Table,
        row_heads: usize,
    ) -> Result<(), FormatError> {
        if tag != "tbody" && groups.iter().all(|(rows, _)| rows_are_empty(rows)) {
            return Ok(());
        }
        self.doc.fresh_line();
        self.doc
            .open_block(tag, &table_part_attributes(self.identifier_prefix, attr));
        for (rows, is_head) in groups {
            for (attr, cells) in grid_rows(rows, table.columns.len()).map_err(error)? {
                self.doc.fresh_line();
                self.doc
                    .open_block("tr", &table_part_attributes(self.identifier_prefix, attr));
                let (heads, data): (Vec<_>, Vec<_>) = cells
                    .iter()
                    .partition(|cell| *is_head || cell.column < row_heads);
                for (index, cell) in heads.into_iter().enumerate() {
                    if index > 0 {
                        self.doc.fresh_line();
                    }
                    self.table_cell("th", cell, table)?;
                }
                for (index, cell) in data.into_iter().enumerate() {
                    if index > 0 {
                        self.doc.fresh_line();
                    }
                    self.table_cell("td", cell, table)?;
                }
                self.doc.close_block("tr");
            }
        }
        self.doc.close_block(tag);
        Ok(())
    }

    fn table_cell(
        &mut self,
        tag: &str,
        placed: &GridCell<'_>,
        table: &Table,
    ) -> Result<(), FormatError> {
        let alignment = match placed.cell.map(|cell| cell.alignment) {
            None | Some(Alignment::Default) => table.columns[placed.column].alignment,
            Some(alignment) => alignment,
        };
        let mut attributes: Attributes = match alignment {
            Alignment::Left => Some("left"),
            Alignment::Right => Some("right"),
            Alignment::Center => Some("center"),
            Alignment::Default => None,
        }
        .map(|alignment| attribute("align", alignment))
        .into_iter()
        .collect();
        for (name, span) in [
            ("rowspan", placed.row_span),
            ("colspan", placed.column_span),
        ] {
            if span != 1 {
                attributes.push(attribute(name, span.to_string()));
            }
        }
        if let Some(cell) = placed.cell {
            attributes.extend(id_attribute(self.identifier_prefix, &cell.attr));
            attributes.extend(known_attributes(
                &cell.attr,
                &[
                    "abbr",
                    "align",
                    "axis",
                    "char",
                    "charoff",
                    "content-type",
                    "headers",
                    "scope",
                    "style",
                    "valign",
                ],
            ));
        }
        self.doc.open(tag, &attributes);
        match placed.cell.map(|cell| cell.blocks.as_slice()) {
            Some([Block::Plain(inlines)]) => self.cell_inlines(inlines),
            Some(blocks) => self.unbroken_blocks(blocks, |block| {
                matches!(
                    block,
                    Block::BlockQuote(_)
                        | Block::Div(..)
                        | Block::Figure(..)
                        | Block::LineBlock(_)
                        | Block::Header(..)
                        | Block::Table(_)
                )
            })?,
            None => {}
        }
        self.doc.close(tag);
        Ok(())
    }

    /// Text placed directly in a cell, the only place that may hold breaks.
    fn cell_inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            if *inline == Inline::LineBreak {
                self.doc.raw("<break/>");
            } else {
                self.inline(inline);
            }
        }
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

    fn inline(&mut self, inline: &Inline) {
        match inline {
            Inline::Str(text) => self.doc.text(text),
            Inline::Space => self.doc.space(),
            Inline::SoftBreak => self.doc.soft_break(),
            Inline::LineBreak => self.doc.newline(),
            Inline::Emph(children) => self.element("italic", &[], children),
            Inline::Underline(children) => self.element("underline", &[], children),
            Inline::Strong(children) => self.element("bold", &[], children),
            Inline::Strikeout(children) => self.element("strike", &[], children),
            Inline::Superscript(children) => self.element("sup", &[], children),
            Inline::Subscript(children) => self.element("sub", &[], children),
            Inline::SmallCaps(children) => self.element("sc", &[], children),
            Inline::Quoted(kind, children) => {
                let (open, close) = quotation_marks(*kind);
                self.doc.raw(&open.to_string());
                self.inlines(children);
                self.doc.raw(&close.to_string());
            }
            Inline::Cite(_, children) => self.inlines(children),
            Inline::Code(attr, text) => {
                self.doc
                    .open("monospace", &code_attributes(self.identifier_prefix, attr));
                self.doc.text(text);
                self.doc.close("monospace");
            }
            Inline::Math(kind, source) => self.math(*kind, source),
            Inline::RawInline(format, markup) => {
                if format == "jats" {
                    self.doc.raw(markup);
                }
            }
            Inline::Link(attr, label, target) => self.link(attr, label, target),
            Inline::Image(attr, alternate, target) => {
                self.graphic("inline-graphic", attr, alternate, target);
            }
            Inline::Note(blocks) => self.note(blocks),
            Inline::Span(attr, children) => self.span(attr, children),
        }
    }

    fn math(&mut self, kind: MathType, source: &str) {
        let (tag, display) = match kind {
            MathType::InlineMath => ("inline-formula", "inline"),
            MathType::DisplayMath => ("disp-formula", "block"),
        };
        let mathml = prefixed_mathml(source, kind, false).map(|mathml| {
            format!("<mml:math display=\"{display}\" xmlns:mml=\"http://www.w3.org/1998/Math/MathML\">{mathml}</mml:math>")
        });
        let tex = format!("<![CDATA[{source}]]>");
        self.doc.open(tag, &[]);
        match (mathml, self.profile) {
            // This tag set has no element for TeX.
            (mathml, JatsProfile::ArticleAuthoring) => {
                self.doc.raw(&mathml.unwrap_or(tex));
            }
            (Some(mathml), _) => {
                self.doc.raw("<alternatives>");
                self.doc.fresh_line();
                self.doc.raw(&format!("<tex-math>{tex}</tex-math>"));
                self.doc.fresh_line();
                self.doc.raw(&format!("{mathml}</alternatives>"));
            }
            (None, _) => self.doc.raw(&format!("<tex-math>{tex}</tex-math>")),
        }
        self.doc.close(tag);
    }

    fn link(&mut self, attr: &Attr, label: &[Inline], target: &Target) {
        if let Some((address, true)) = email_link(label, &target.url) {
            self.doc.open("email", &[]);
            self.doc.text(address);
            self.doc.close("email");
            return;
        }
        let mut attributes = id_attribute(self.identifier_prefix, attr);
        if let Some(fragment) = target.url.strip_prefix('#') {
            if !label.is_empty() {
                attributes.push(attribute("alt", text_of(label)));
            }
            attributes.push(attribute(
                "rid",
                format!("{}{}", self.identifier_prefix, nc_name(fragment)),
            ));
            attributes.extend(known_attributes(attr, &["ref-type", "specific-use"]));
            if label.is_empty() {
                self.doc.empty("xref", &attributes);
            } else {
                self.element("xref", &attributes, label);
            }
            return;
        }
        attributes.push(attribute("ext-link-type", "uri"));
        attributes.push(attribute("xlink:href", target.url.as_str()));
        if !target.title.is_empty() {
            attributes.push(attribute("xlink:title", target.title.as_str()));
        }
        attributes.extend(known_attributes(
            attr,
            &[
                "assigning-authority",
                "specific-use",
                "xlink:actuate",
                "xlink:role",
                "xlink:show",
                "xlink:type",
            ],
        ));
        self.element("ext-link", &attributes, label);
    }

    fn graphic(&mut self, tag: &str, attr: &Attr, alternate: &[Inline], target: &Target) {
        let (media, subtype) = media_type(&target.url);
        let mut attributes = id_attribute(self.identifier_prefix, attr);
        attributes.extend([
            attribute("mimetype", key_value(attr, "mimetype").unwrap_or(media)),
            attribute(
                "mime-subtype",
                key_value(attr, "mime-subtype").unwrap_or(subtype),
            ),
            attribute("xlink:href", target.url.as_str()),
        ]);
        if !target.title.is_empty() {
            attributes.push(attribute("xlink:title", target.title.as_str()));
        }
        attributes.extend(known_attributes(
            attr,
            &[
                "baseline-shift",
                "content-type",
                "specific-use",
                "xlink:actuate",
                "xlink:href",
                "xlink:role",
                "xlink:show",
                "xlink:type",
            ],
        ));
        if alternate.is_empty() {
            self.doc.empty(tag, &attributes);
        } else {
            self.doc.open_block(tag, &attributes);
            self.doc.open("alt-text", &[]);
            self.doc.text(&text_of(alternate));
            self.doc.close("alt-text");
            self.doc.close_block(tag);
        }
    }

    fn note(&mut self, blocks: &[Block]) {
        // Block errors are table limits, which the table reports when it is
        // written at block level.
        if self.profile == JatsProfile::ArticleAuthoring {
            self.doc.open_block("fn", &[]);
            let _ = self.wrapped_blocks(blocks, |block| {
                !matches!(block, Block::Plain(_) | Block::Para(_))
            });
            self.doc.close_block("fn");
            return;
        }
        let number = self.notes.len() + 1;
        let note = format!("{}fn{number}", self.identifier_prefix);
        self.doc.element_text(
            "xref",
            &[attribute("ref-type", "fn"), attribute("rid", note.as_str())],
            &number.to_string(),
        );
        let empty = self.doc.nested();
        let outer = std::mem::replace(&mut self.doc, empty);
        self.doc.open_block("fn", &[attribute("id", note.as_str())]);
        self.doc.element_text("label", &[], &number.to_string());
        let _ = self.unbroken_blocks(&demoted(blocks), |block| {
            !matches!(block, Block::Plain(_) | Block::Para(_))
        });
        self.doc.close_block("fn");
        let note = std::mem::replace(&mut self.doc, outer);
        // Pandoc numbers a note inside a note like the outer one, which then
        // takes its place.
        self.notes.truncate(number - 1);
        self.notes.push(note);
    }

    fn front_matter(&mut self, document: &Document) -> Result<(), FormatError> {
        let (public, system) = self.profile.doctype();
        self.doc.raw(&format!("<?xml version=\"1.0\" encoding=\"utf-8\" ?>\n<!DOCTYPE article PUBLIC \"{public}\"\n                  \"{system}\">\n<article xmlns:mml=\"http://www.w3.org/1998/Math/MathML\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" dtd-version=\"1.2\" article-type=\"other\">\n<front>\n"));
        if self.profile != JatsProfile::ArticleAuthoring {
            self.doc.raw("<journal-meta>\n<journal-id></journal-id>\n<journal-title-group>\n</journal-title-group>\n<issn></issn>\n<publisher>\n<publisher-name></publisher-name>\n</publisher>\n</journal-meta>\n");
        }
        self.doc.raw("<article-meta>\n");
        if let Some(MetaValue::Inlines(title)) = document.metadata.get("title") {
            self.doc.raw("<title-group>\n");
            self.element("article-title", &[], title);
            self.doc.raw("\n</title-group>\n");
        }
        if let Some(MetaValue::List(authors)) = document.metadata.get("author") {
            self.doc.raw("<contrib-group>\n");
            for author in authors {
                self.doc.raw("<contrib contrib-type=\"author\">\n");
                self.contributor(author);
                self.doc.raw("</contrib>\n");
            }
            self.doc.raw("</contrib-group>\n");
        }
        self.doc.raw("<permissions>\n</permissions>\n");
        if let Some(MetaValue::Blocks(blocks)) = document.metadata.get("abstract") {
            self.doc.raw("<abstract>\n");
            self.blocks(blocks)?;
            self.doc.raw("</abstract>\n");
        }
        self.doc.raw("</article-meta>\n</front>\n<body>\n");
        Ok(())
    }

    fn contributor(&mut self, author: &MetaValue) {
        let MetaValue::Map(fields) = author else {
            self.metadata_element("string-name", Some(author));
            return;
        };
        if fields.contains_key("given-names") || fields.contains_key("surname") {
            self.doc.raw("<name>\n");
            self.metadata_element("surname", fields.get("surname"));
            self.metadata_element("given-names", fields.get("given-names"));
            self.doc.raw("</name>\n");
        } else if let Some(name) = fields.get("name") {
            self.metadata_element("string-name", Some(name));
        } else {
            // The template sees only that the author is set.
            self.doc.raw("<string-name>true</string-name>\n");
        }
        if fields.contains_key("affiliation") {
            self.doc.raw("<aff id=\"aff-\">\n<institution-wrap>\n<institution></institution>\n</institution-wrap>\n</aff>\n");
        }
    }

    fn metadata_element(&mut self, tag: &str, value: Option<&MetaValue>) {
        self.doc.open(tag, &[]);
        match value {
            Some(MetaValue::Inlines(inlines)) => self.inlines(inlines),
            Some(MetaValue::String(text)) => self.doc.text(text),
            _ => {}
        }
        self.doc.close(tag);
        self.doc.raw("\n");
    }

    fn back_matter(&mut self, references: Option<References>) -> Result<(), FormatError> {
        self.doc.raw("</body>\n<back>\n");
        if let Some(References { title, block }) = references {
            if section_parts(&block).is_some() {
                self.section(&block)?;
            } else if let Block::Div(_, children) = &block {
                self.doc.open_block("ref-list", &[]);
                self.element("title", &[], &title);
                self.blocks(children)?;
                self.doc.close_block("ref-list");
            }
            self.doc.fresh_line();
        }
        if !self.notes.is_empty() {
            self.doc.open_block("fn-group", &[]);
            for note in std::mem::take(&mut self.notes) {
                self.doc.fresh_line();
                self.doc.append(note);
            }
            self.doc.close_block("fn-group");
            self.doc.fresh_line();
        }
        self.doc.raw("</back>\n</article>\n");
        Ok(())
    }

    fn span(&mut self, attr: &Attr, children: &[Inline]) {
        let mut attributes = id_attribute(self.identifier_prefix, attr);
        attributes.extend(key_value(attr, "lang").map(|language| attribute("xml:lang", language)));
        attributes.extend(known_attributes(attr, &["alt", "specific-use"]));
        let content_type =
            key_value(attr, "content-type").or_else(|| attr.classes.first().map(String::as_str));
        let tag = if let Some(content_type) = content_type {
            attributes.push(attribute("content-type", content_type));
            attributes.extend(known_attributes(
                attr,
                &[
                    "rid",
                    "vocab",
                    "vocab-identifier",
                    "vocab-term",
                    "vocab-term-identifier",
                ],
            ));
            "named-content"
        } else {
            attributes.extend(known_attributes(attr, STYLE_ATTRIBUTES));
            if attributes.is_empty() {
                return self.inlines(children);
            }
            "styled-content"
        };
        self.element(tag, &attributes, children);
    }
}

fn id_attribute(prefix: &str, attr: &Attr) -> Attributes {
    if attr.identifier.is_empty() {
        Vec::new()
    } else {
        vec![attribute(
            "id",
            format!("{prefix}{}", nc_name(&attr.identifier)),
        )]
    }
}

const STYLE_ATTRIBUTES: &[&str] = &["style", "style-detail", "style-type", "toggle"];

/// Key-value pairs whose names the target element defines, in source order.
fn known_attributes(attr: &Attr, names: &[&str]) -> Attributes {
    attr.key_values
        .iter()
        .filter(|(name, _)| names.contains(&name.as_str()))
        .cloned()
        .collect()
}

fn code_attributes(prefix: &str, attr: &Attr) -> Attributes {
    let mut attributes = id_attribute(prefix, attr);
    attributes.extend(code_language(attr).map(|language| attribute("language", language)));
    attributes.extend(known_attributes(
        attr,
        &[
            "code-type",
            "code-version",
            "executable",
            "language-version",
            "orientation",
            "platforms",
            "position",
            "specific-use",
        ],
    ));
    attributes
}

fn table_part_attributes(prefix: &str, attr: &Attr) -> Attributes {
    let mut attributes = id_attribute(prefix, attr);
    attributes.extend(known_attributes(
        attr,
        &[
            "align",
            "char",
            "charoff",
            "content-type",
            "style",
            "valign",
        ],
    ));
    attributes
}

/// Spell an identifier as an XML name without colons: characters that are not
/// allowed become `U` and their code point.
fn nc_name(identifier: &str) -> String {
    let mut name = String::with_capacity(identifier.len());
    for (index, character) in identifier.chars().enumerate() {
        let allowed = character == '_'
            || character.is_alphabetic()
            || index > 0 && (character.is_numeric() || matches!(character, '-' | '.'));
        if allowed {
            name.push(character);
        } else {
            name.push_str(&format!("U{:04X}", u32::from(character)));
        }
    }
    name
}

/// Headings turned into paragraphs, for elements that cannot hold sections.
fn demoted(blocks: &[Block]) -> Vec<Block> {
    blocks
        .iter()
        .map(|block| match block {
            Block::Header(_, _, title) => Block::Para(title.clone()),
            Block::Div(attr, children) => {
                let attr = if attr.identifier == "refs" {
                    Attr::empty()
                } else {
                    attr.clone()
                };
                Block::Div(attr, demoted(children))
            }
            Block::BlockQuote(children) => Block::BlockQuote(demoted(children)),
            other => other.clone(),
        })
        .collect()
}

/// Media type and subtype by file extension; the subtype is empty when the
/// extension says nothing.
fn media_type(url: &str) -> (&'static str, &'static str) {
    let name = url.rsplit('/').next().unwrap_or(url);
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    match extension.to_ascii_lowercase().as_str() {
        "png" => ("image", "png"),
        "jpg" | "jpeg" | "jpe" => ("image", "jpeg"),
        "gif" => ("image", "gif"),
        "svg" | "svgz" => ("image", "svg+xml"),
        "tif" | "tiff" => ("image", "tiff"),
        "bmp" => ("image", "x-ms-bmp"),
        "webp" => ("image", "webp"),
        "ico" => ("image", "vnd.microsoft.icon"),
        "emf" => ("image", "x-emf"),
        "wmf" => ("image", "x-wmf"),
        "avif" => ("image", "avif"),
        "jxl" => ("image", "jxl"),
        "psd" => ("image", "vnd.adobe.photoshop"),
        "xcf" => ("image", "x-xcf"),
        "pdf" => ("application", "pdf"),
        "eps" => ("application", "eps"),
        "ps" => ("application", "postscript"),
        "tex" => ("application", "x-tex"),
        "zip" => ("application", "zip"),
        "gz" => ("application", "gzip"),
        "html" | "htm" => ("text", "html"),
        "txt" => ("text", "plain"),
        "mp4" => ("video", "mp4"),
        "m4v" => ("video", "x-m4v"),
        "webm" => ("video", "webm"),
        "mov" => ("video", "quicktime"),
        "avi" => ("video", "x-msvideo"),
        "mkv" => ("video", "x-matroska"),
        "flv" => ("video", "x-flv"),
        "mpg" | "mpeg" => ("video", "mpeg"),
        "ogv" => ("video", "ogg"),
        "mp3" => ("audio", "mpeg"),
        "m4a" => ("audio", "mp4"),
        "ogg" | "oga" => ("audio", "ogg"),
        "opus" => ("audio", "opus"),
        "flac" => ("audio", "x-flac"),
        "aac" => ("audio", "x-aac"),
        "wav" => ("audio", "x-wav"),
        _ => ("image", ""),
    }
}
