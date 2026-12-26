//! JATS article output for the three tag sets.
use super::element_citations;
use crate::creole::uri::is_haskell_space;
use crate::csl::item::Item;
use crate::extensions::Extensions;
use crate::layout::Doc;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template::{self, FragmentWriter, TemplateContext, TemplateValue};
use crate::tiki::identifiers::is_letter;
use crate::xml_doc::{
    Attributes, GridCell, XmlDoc, attribute, code_language, email_link, escape, grid_rows,
    into_sections, key_value, list_marker, prefixed_mathml, quotation_marks, rows_are_empty,
    section_parts, sections, text_of, uses_mathml,
};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Document, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, MathType, MetaValue, Row, Table, Target,
};
use folio_core::resource::ConversionContext;
use std::borrow::Cow;

/// JATS/BITS article output profiles supported by Pandoc's JATS writer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JatsProfile {
    Archiving,
    ArticleAuthoring,
    Publishing,
}

impl JatsProfile {
    fn format(self) -> &'static str {
        match self {
            Self::Archiving => "jats_archiving",
            Self::ArticleAuthoring => "jats_articleauthoring",
            Self::Publishing => "jats_publishing",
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
        if let Cow::Owned(blocks) = open_references(&document.blocks) {
            document.blocks = blocks;
        }
        if options.number_sections {
            document = crate::passes::annotate_section_numbers(&document, &[]);
        }
        let mut jats = Jats {
            doc: XmlDoc::new(options),
            profile: self.profile,
            number_sections: options.number_sections,
            notes: Vec::new(),
            identifier_prefix: &options.identifier_prefix,
            demotes: false,
            references: Extensions::of_writer(self.profile.format(), options)
                .has("element_citations")
                .then(|| element_citations::cited_items(&document)),
        };
        let mut variables = template::begin(&document, options, &mut jats)?;
        let mut body = into_sections(std::mem::take(&mut document.blocks)).map_err(error)?;
        let references = take_references(&mut body);
        jats.blocks(&body)?;
        drop(body);
        if let Some(variables) = &mut variables {
            // Only a title of one line counts as one.
            let title = match document.metadata.get("title") {
                // A plain string is one word.
                Some(MetaValue::String(title)) => vec![Inline::Str(title.clone())],
                _ => template::line_field(&document, "title"),
            };
            let notes = jats.notes.len();
            let empty = jats.doc.nested();
            let outer = std::mem::replace(&mut jats.doc, empty);
            jats.cell_inlines(&title);
            let title = std::mem::replace(&mut jats.doc, outer);
            // The first rendering, with the other metadata, kept its notes;
            // this one follows the text and only takes their numbers.
            jats.notes.truncate(notes);
            variables.insert("title", title.into_doc());
        }
        let output = if let Some(mut variables) = variables {
            variables.define("mathml", uses_mathml(options));
            if options.template.variables.value("date").is_none() {
                set_date(&mut variables, &document);
            }
            let body = jats.doc.nested();
            let body = std::mem::replace(&mut jats.doc, body);
            jats.back_matter(references)?;
            variables.define("back", jats.doc.into_doc());
            template::fill(self.profile.format(), options, variables, body.into_doc())?
        } else {
            jats.doc.render()
        };
        sink.write_main(output.as_bytes())
            .map_err(|e| error(e.to_string()))
    }
}

/// Text in metadata always is a paragraph.
fn paragraphs(blocks: &[Block]) -> Vec<Block> {
    blocks
        .iter()
        .map(|block| match block {
            Block::Plain(inlines) => Block::Para(inlines.clone()),
            block => block.clone(),
        })
        .collect()
}

/// Split a date into its parts for the template. A date that is no single day
/// is left out, unless the document gives the parts itself.
fn set_date(variables: &mut TemplateContext, document: &Document) {
    let Some(value) = document.metadata.get("date") else {
        return;
    };
    let date = match value {
        MetaValue::Map(_) | MetaValue::List(_) | MetaValue::Bool(_) => return,
        MetaValue::Blocks(_) => None,
        value => crate::html::page::date_of(value),
    };
    let Some(date) = date else {
        variables.remove("date");
        return;
    };
    let mut parts = date
        .split('-')
        .map(|part| part.trim_start_matches('0').to_owned());
    let fields = ["year", "month", "day"]
        .into_iter()
        .map(|name| (name.to_owned(), parts.next().unwrap_or_default().into()))
        .chain([("iso-8601".to_owned(), date.as_str().into())])
        .collect();
    variables.insert("date", TemplateValue::Map(fields));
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

/// Give the first reference list at the top level a section of its own, without
/// a title, unless a heading comes right before it.
fn open_references(blocks: &[Block]) -> Cow<'_, [Block]> {
    let Some(index) = blocks.iter().position(is_references) else {
        return Cow::Borrowed(blocks);
    };
    if index > 0 && matches!(blocks[index - 1], Block::Header(..)) {
        return Cow::Borrowed(blocks);
    }
    let mut blocks = blocks.to_vec();
    blocks.insert(index, Block::Header(1, Attr::empty(), Vec::new()));
    Cow::Owned(blocks)
}

/// Take the first top-level section that is or starts with a reference list
/// out of the body. A heading before the list becomes its title, and what
/// follows the list goes to the end.
fn take_references(body: &mut Vec<Block>) -> Option<References> {
    let index = body.iter().position(|block| {
        is_references(block) ||
        section_parts(block).is_some()
            && matches!(block, Block::Div(_, children) if children.get(1).is_some_and(is_references))
    })?;
    let block = body.remove(index);
    if is_references(&block) {
        let title = Vec::new();
        return Some(References { title, block });
    }
    let Block::Div(_, mut children) = block else {
        return None;
    };
    body.extend(children.split_off(2));
    let block = children.pop()?;
    let title = match children.pop() {
        Some(Block::Header(_, _, title)) => title,
        _ => Vec::new(),
    };
    Some(References { title, block })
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
    /// Whether headings here are paragraphs, as in lists and notes.
    demotes: bool,
    /// What a reference list holds instead of its text, if that is wanted.
    references: Option<Vec<Item>>,
}

impl FragmentWriter for Jats<'_> {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let empty = self.doc.nested();
        let outer = std::mem::replace(&mut self.doc, empty);
        Jats::inlines(self, inlines);
        Ok(std::mem::replace(&mut self.doc, outer).into_doc())
    }

    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let empty = self.doc.nested();
        let outer = std::mem::replace(&mut self.doc, empty);
        let result = self.wrapped_blocks(&sections(&paragraphs(blocks)).map_err(error)?, |_| false);
        let content = std::mem::replace(&mut self.doc, outer);
        result.map(|()| content.into_doc())
    }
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
            let is_paragraph = self.demotes && matches!(block, Block::Header(..));
            if !is_paragraph && needs_wrapper(block) {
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

    /// Render what an element holds that cannot contain sections.
    fn demoting<T>(&mut self, demotes: bool, render: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::replace(&mut self.demotes, demotes);
        let result = render(self);
        self.demotes = outer;
        result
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

    fn text_block(&mut self, inlines: &[Inline]) {
        if let [Inline::Image(attr, alternate, target)] = inlines {
            self.graphic("graphic", attr, alternate, target);
        } else {
            self.paragraph(inlines);
        }
    }

    fn paragraph(&mut self, inlines: &[Inline]) {
        self.element("p", &[], inlines);
    }

    fn block(&mut self, block: &Block) -> Result<(), FormatError> {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => self.text_block(inlines),
            Block::Header(_, _, title) if self.demotes => self.text_block(title),
            Block::Div(attr, children) if self.demotes => {
                let empty = Attr::empty();
                let attr = if attr.identifier == "refs" {
                    &empty
                } else {
                    attr
                };
                self.division(attr, children)?;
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
                if format.eq_ignore_ascii_case("jats") {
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
                    for definition in definitions {
                        self.demoting(true, |jats| {
                            jats.wrapped_blocks(definition, |block| {
                                !matches!(block, Block::Plain(_) | Block::Para(_))
                            })
                        })?;
                    }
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
        // The heading's attributes come before the division's, and win.
        for name in ["sec-type", "specific-use"] {
            attributes.extend(known_attributes(section, &[name]).into_iter().next());
        }
        self.doc.open_block("sec", &attributes);
        if self.number_sections
            && let Some(number) = crate::passes::section_number(attr)
        {
            self.doc.open("label", &[]);
            self.doc.text(number);
            self.doc.close("label");
            self.doc.fresh_line();
        }
        self.doc.open("title", &[]);
        self.cell_inlines(title);
        self.doc.close("title");
        self.blocks(content)?;
        self.doc.close_block("sec");
        Ok(())
    }

    fn division(&mut self, attr: &Attr, children: &[Block]) -> Result<(), FormatError> {
        if attr.identifier == "refs" {
            self.doc.open_block("ref-list", &[]);
            self.reference_entries(children)?;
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
            self.demoting(true, |jats| {
                jats.wrapped_blocks(item, |block| {
                    !matches!(
                        block,
                        Block::Plain(_)
                            | Block::Para(_)
                            | Block::BulletList(_)
                            | Block::OrderedList(..)
                            | Block::DefinitionList(_)
                    )
                })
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
        if body.is_empty() || body.iter().all(|block| matches!(block, Block::Figure(..))) {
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
        // The notes of the caption are numbered after those of the cells.
        let nested = self.doc.nested();
        let outer = std::mem::replace(&mut self.doc, nested);
        self.table_grid(table)?;
        let grid = std::mem::replace(&mut self.doc, outer);
        self.doc.open_block("table-wrap", &[]);
        if !table.caption.long.is_empty() {
            self.doc.open_block("caption", &[]);
            self.wrapped_blocks(&table.caption.long, |block| {
                !matches!(block, Block::Plain(_) | Block::Para(_))
            })?;
            self.doc.close_block("caption");
            self.doc.fresh_line();
        }
        self.doc.append(grid);
        self.doc.close_block("table-wrap");
        Ok(())
    }

    fn table_grid(&mut self, table: &Table) -> Result<(), FormatError> {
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
        if (tag == "thead" && table.columns.is_empty())
            || (tag != "tbody" && groups.iter().all(|(rows, _)| rows_are_empty(rows)))
        {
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

    /// Text placed directly in a cell or a title, which may hold breaks.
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
            Inline::LineBreak => self.doc.fresh_line(),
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
                if format.eq_ignore_ascii_case("jats") {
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
            if fragment.starts_with("ref-") {
                attributes.push(attribute("ref-type", "bibr".to_owned()));
            }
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
            let text = text_of(alternate);
            let words = text.split(is_haskell_space).filter(|word| !word.is_empty());
            for (index, word) in words.enumerate() {
                if index > 0 {
                    self.doc.space();
                }
                // Pandoc escapes nothing here. Quotes are safe to follow.
                self.doc.raw(&escape(word).replace("&quot;", "\""));
            }
            self.doc.close("alt-text");
            self.doc.close_block(tag);
        }
    }

    fn note(&mut self, blocks: &[Block]) {
        // Block errors are table limits, which the table reports when it is
        // written at block level.
        if self.profile == JatsProfile::ArticleAuthoring {
            self.doc.open_block("fn", &[]);
            let _ = self.demoting(false, |jats| {
                jats.wrapped_blocks(blocks, |block| {
                    !matches!(block, Block::Plain(_) | Block::Para(_))
                })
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
        let _ = self.demoting(true, |jats| {
            jats.unbroken_blocks(blocks, |block| {
                !matches!(block, Block::Plain(_) | Block::Para(_))
            })
        });
        self.doc.close_block("fn");
        let note = std::mem::replace(&mut self.doc, outer);
        // Pandoc numbers a note inside a note like the outer one, which then
        // takes its place.
        self.notes.truncate(number - 1);
        self.notes.push(note);
    }

    fn reference_entries(&mut self, children: &[Block]) -> Result<(), FormatError> {
        let Some(items) = self.references.as_ref().filter(|items| !items.is_empty()) else {
            return self.blocks(children);
        };
        element_citations::write(&mut self.doc, self.identifier_prefix, items);
        Ok(())
    }

    fn back_matter(&mut self, references: Option<References>) -> Result<(), FormatError> {
        if let Some(References { title, block }) = references {
            if section_parts(&block).is_some() {
                self.section(&block)?;
            } else if let Block::Div(_, children) = &block {
                self.doc.open_block("ref-list", &[]);
                self.element("title", &[], &title);
                self.reference_entries(children)?;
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

pub(super) fn id_attribute(prefix: &str, attr: &Attr) -> Attributes {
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
            || is_letter(character)
            || index > 0
                && matches!(
                    character,
                    '0'..='9' | '-' | '.' | '\u{b7}' | '\u{300}'..='\u{36f}' | '\u{203f}' | '\u{2040}'
                );
        if allowed {
            name.push(character);
        } else {
            name.push_str(&format!("U{:04X}", u32::from(character)));
        }
    }
    name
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
        "tga" => ("image", "x-tga"),
        "bmp" => ("image", "x-ms-bmp"),
        "xbm" => ("image", "x-xbitmap"),
        "xpm" => ("image", "x-xpixmap"),
        "pbm" => ("image", "x-portable-bitmap"),
        "pgm" => ("image", "x-portable-graymap"),
        "ppm" => ("image", "x-portable-pixmap"),
        "pcx" => ("image", "vnd.zbrush.pcx"),
        "ras" => ("image", "x-cmu-raster"),
        "wbmp" => ("image", "vnd.wap.wbmp"),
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
        "pnm" => ("image", "x-portable-anymap"),
        "apng" => ("image", "apng"),
        "jng" => ("image", "x-jng"),
        "djvu" | "djv" => ("image", "vnd.djvu"),
        "cdr" => ("image", "x-coreldraw"),
        "rgb" => ("image", "x-rgb"),
        "xwd" => ("image", "x-xwindowdump"),
        "fig" => ("application", "x-xfig"),
        "dwg" => ("image", "vnd.dwg"),
        "dxf" => ("image", "vnd.dxf"),
        "css" => ("text", "css"),
        "js" => ("text", "javascript"),
        "json" => ("application", "json"),
        "xml" => ("application", "xml"),
        "csv" => ("text", "csv"),
        "md" => ("text", "markdown"),
        "doc" => ("application", "msword"),
        "docx" => (
            "application",
            "vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        "odt" => ("application", "vnd.oasis.opendocument.text"),
        "epub" => ("application", "epub+zip"),
        "rtf" => ("application", "rtf"),
        "swf" => ("application", "x-shockwave-flash"),
        "tar" => ("application", "x-tar"),
        "bz2" => ("application", "x-bzip"),
        "xz" => ("application", "x-xz"),
        "7z" => ("application", "x-7z-compressed"),
        "mid" | "midi" => ("audio", "midi"),
        "wma" => ("audio", "x-ms-wma"),
        "wmv" => ("video", "x-ms-wmv"),
        "3gp" => ("video", "3gpp"),
        "ts" => ("text", "texmacs"),
        "qt" => ("video", "quicktime"),
        "aif" | "aiff" => ("audio", "x-aiff"),
        "au" => ("audio", "basic"),
        "mka" => ("audio", "x-matroska"),
        "weba" => ("audio", "webm"),
        "jfif" => ("image", "jpeg"),
        "ief" => ("image", "ief"),
        "ktx" => ("image", "ktx"),
        "btif" => ("image", "prs.btif"),
        "cgm" => ("image", "cgm"),
        "g3" => ("image", "g3fax"),
        "jpm" => ("video", "jpm"),
        "art" => ("image", "x-jg"),
        "pat" => ("image", "x-coreldrawpattern"),
        "cdt" => ("image", "x-coreldrawtemplate"),
        "cpt" => ("image", "x-corelphotopaint"),
        _ => ("image", ""),
    }
}
