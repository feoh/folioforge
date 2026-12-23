//! InDesign ICML writer.
use crate::common::media::stored;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::xml_doc::{
    Attributes, XmlDoc, attribute, blocks_to_inlines, haskell_double, key_value, parse_dimension,
    quotation_marks, short_decimal, simple_table, xml_id,
};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Document, Inline, ListAttributes, ListNumberStyle, MathType,
    Table, Target,
};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::collections::{BTreeSet, HashMap};

pub struct IcmlWriter;

impl Writer for IcmlWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut icml = Icml {
            doc: XmlDoc::new(options),
            context,
            links: 0,
            hyperlinks: Vec::new(),
            paragraph_styles: BTreeSet::new(),
            character_styles: BTreeSet::new(),
            document,
            image_sizes: HashMap::new(),
        };
        icml.blocks(&Vec::new(), &document.blocks)?;
        let body = icml.doc.render();
        let output = if options.standalone {
            icml.standalone(&body, options)
        } else {
            body
        };
        sink.write_main(output.as_bytes())
            .map_err(|e| error(format!("failed writing output: {e}")))
    }
}

fn error(message: impl Into<String>) -> FormatError {
    FormatError::new("icml", message)
}

/// Names of the styles that apply, from the outermost inwards.
type Styles = Vec<String>;

fn with(styles: &Styles, name: &str) -> Styles {
    let mut styles = styles.clone();
    styles.push(name.to_owned());
    styles
}

const FIRST_ITEM: &str = "first";
const BEGINS_WITH: &str = "beginsWith-";
const SEPARATOR: &str = " > ";
const NORMAL_CHARACTER: &str = "$ID/NormalCharacterStyle";

struct Hyperlink {
    number: usize,
    url: String,
}

struct Icml<'a> {
    doc: XmlDoc,
    context: &'a mut ConversionContext,
    links: usize,
    hyperlinks: Vec<Hyperlink>,
    paragraph_styles: BTreeSet<String>,
    character_styles: BTreeSet<String>,
    document: &'a Document,
    image_sizes: HashMap<String, (f64, f64)>,
}

impl Icml<'_> {
    fn blocks(&mut self, styles: &Styles, blocks: &[Block]) -> Result<(), FormatError> {
        let mut is_first = true;
        for block in blocks {
            if is_blank(block) {
                continue;
            }
            self.separate(&mut is_first);
            self.block(styles, block)?;
        }
        Ok(())
    }

    /// Put a paragraph break before every piece but the first.
    fn separate(&mut self, is_first: &mut bool) {
        self.doc.fresh_line();
        if !std::mem::replace(is_first, false) {
            self.doc.raw("<Br />");
            self.doc.fresh_line();
        }
    }

    fn block(&mut self, styles: &Styles, block: &Block) -> Result<(), FormatError> {
        match block {
            Block::Plain(inlines) => self.paragraph(styles, "", inlines),
            Block::Para(inlines) => self.paragraph(&with(styles, "Paragraph"), "", inlines),
            Block::LineBlock(lines) => self.paragraph(
                &with(styles, "Paragraph"),
                "",
                &lines.join(&Inline::LineBreak),
            ),
            Block::CodeBlock(_, code) => {
                self.paragraph(&with(styles, "CodeBlock"), "", &[Inline::Str(code.clone())])
            }
            Block::RawBlock(_, markup) => self.doc.raw(markup),
            Block::BlockQuote(children) => self.blocks(&with(styles, "Blockquote"), children)?,
            Block::OrderedList(attributes, items) => {
                self.list(&with(styles, "NumList"), Some(attributes), items)?;
            }
            Block::BulletList(items) => self.list(&with(styles, "BulList"), None, items)?,
            Block::DefinitionList(items) => {
                let mut is_first = true;
                for (term, definitions) in items {
                    self.separate(&mut is_first);
                    self.paragraph(&with(styles, "DefListTerm"), "", term);
                    for definition in definitions {
                        if definition.iter().all(is_blank) {
                            continue;
                        }
                        self.separate(&mut is_first);
                        self.blocks(&with(styles, "DefListDef"), definition)?;
                    }
                }
            }
            Block::Header(level, attr, title) => {
                let unnumbered = if attr.classes.iter().any(|class| class == "unnumbered") {
                    " (unnumbered)"
                } else {
                    ""
                };
                self.paragraph(
                    &with(styles, &format!("Header{level}{unnumbered}")),
                    &attr.identifier,
                    title,
                );
            }
            Block::HorizontalRule => {}
            Block::Table(table) => self.table(styles, table)?,
            Block::Figure(_, caption, content) => self.figure(styles, caption, content)?,
            Block::Div(attr, children) => match key_value(attr, "custom-style") {
                Some(name) => self.blocks(&with(styles, name), children)?,
                None => self.blocks(styles, children)?,
            },
        }
        Ok(())
    }

    fn list(
        &mut self,
        styles: &Styles,
        attributes: Option<&ListAttributes>,
        items: &[Vec<Block>],
    ) -> Result<(), FormatError> {
        let mut first_piece = true;
        for (index, item) in items.iter().enumerate() {
            let mut item_styles = styles.clone();
            if index == 0 {
                item_styles.push(FIRST_ITEM.into());
            }
            if let Some(attributes) = attributes {
                if attributes.start > 1 {
                    item_styles.push(format!("{BEGINS_WITH}{}", attributes.start));
                }
                let numbering = match attributes.style {
                    ListNumberStyle::LowerRoman => Some("lowerRoman"),
                    ListNumberStyle::UpperRoman => Some("upperRoman"),
                    ListNumberStyle::LowerAlpha => Some("lowerAlpha"),
                    ListNumberStyle::UpperAlpha => Some("upperAlpha"),
                    ListNumberStyle::DefaultStyle
                    | ListNumberStyle::Example
                    | ListNumberStyle::Decimal => None,
                };
                item_styles.extend(numbering.map(str::to_owned));
            }
            for (position, block) in item.iter().enumerate() {
                if is_blank(block) {
                    continue;
                }
                self.separate(&mut first_piece);
                match block {
                    _ if position == 0 => self.block(&item_styles, block)?,
                    Block::Para(inlines) => {
                        let block = Block::Para(tabbed(inlines));
                        self.block(&with(styles, "subParagraph"), &block)?;
                    }
                    _ => self.block(styles, block)?,
                }
            }
        }
        Ok(())
    }

    fn figure(
        &mut self,
        styles: &Styles,
        caption: &Caption,
        content: &[Block],
    ) -> Result<(), FormatError> {
        if let [Block::Plain(inlines)] = content
            && matches!(inlines.as_slice(), [Inline::Image(..)])
        {
            self.paragraph(&with(styles, "Figure"), "", inlines);
            self.doc.fresh_line();
            self.doc.raw("<Br />");
            self.doc.fresh_line();
            self.paragraph(
                &with(styles, "Caption"),
                "",
                &blocks_to_inlines(&caption.long),
            );
            return Ok(());
        }
        self.blocks(styles, &[content, &caption.long].concat())
    }

    fn table(&mut self, styles: &Styles, table: &Table) -> Result<(), FormatError> {
        let grid = simple_table(table).map_err(error)?;
        let header = grid
            .header
            .as_ref()
            .filter(|row| row.iter().any(|cell| !cell.is_empty()));
        let style = key_value(&table.attr, "custom-style").unwrap_or("Table");
        let columns = grid.rows.first().map_or(0, Vec::len);
        let attributes = [
            attribute("AppliedTableStyle", format!("TableStyle/{style}")),
            attribute("HeaderRowCount", usize::from(header.is_some()).to_string()),
            attribute("BodyRowCount", grid.rows.len().to_string()),
            attribute("ColumnCount", columns.to_string()),
        ];
        self.doc.open_block("Table", &attributes);
        for (index, column) in table.columns.iter().enumerate().take(columns) {
            let mut attributes = vec![attribute("Name", index.to_string())];
            if let Some(width) = column.width.filter(|width| *width > 0.0) {
                attributes.push(attribute(
                    "SingleColumnWidth",
                    haskell_double(500.0 * width),
                ));
            }
            self.doc.fresh_line();
            self.doc.empty("Column", &attributes);
        }
        let rows = header
            .iter()
            .copied()
            .map(|row| (true, row))
            .chain(grid.rows.iter().map(|row| (false, row)));
        for (row_index, (is_header, row)) in rows.enumerate() {
            for (index, cell) in row.iter().enumerate() {
                let mut cell_styles = with(styles, "TablePar");
                if is_header {
                    cell_styles.push("TableHeader".into());
                }
                match table.columns.get(index).map(|column| column.alignment) {
                    Some(Alignment::Left) => cell_styles.push("LeftAlign".into()),
                    Some(Alignment::Right) => cell_styles.push("RightAlign".into()),
                    Some(Alignment::Center) => cell_styles.push("CenterAlign".into()),
                    Some(Alignment::Default) | None => {}
                }
                self.doc.fresh_line();
                self.doc.open_block(
                    "Cell",
                    &[
                        attribute("Name", format!("{index}:{row_index}")),
                        attribute("AppliedCellStyle", "CellStyle/Cell"),
                    ],
                );
                self.blocks(&cell_styles, cell)?;
                self.doc.close_block("Cell");
            }
        }
        self.doc.close_block("Table");
        self.doc.fresh_line();
        self.paragraph(
            &with(styles, "TableCaption"),
            "",
            &blocks_to_inlines(&table.caption.long),
        );
        Ok(())
    }

    fn paragraph(&mut self, styles: &Styles, identifier: &str, inlines: &[Inline]) {
        let name = styles.join(SEPARATOR);
        let mut attributes = Vec::new();
        let is_first = styles.iter().any(|name| name == FIRST_ITEM);
        if is_first
            && let Some(start) = styles
                .iter()
                .rev()
                .find_map(|name| name.strip_prefix(BEGINS_WITH))
        {
            attributes.push(attribute("NumberingStartAt", start));
        }
        attributes.push(attribute(
            "AppliedParagraphStyle",
            if name.is_empty() {
                String::new()
            } else {
                format!("ParagraphStyle/{name}")
            },
        ));
        if is_first {
            attributes.push(attribute("NumberingContinue", "false"));
        }
        self.paragraph_styles.insert(name);
        self.doc.open_block("ParagraphStyleRange", &attributes);
        self.inlines(&Vec::new(), identifier, inlines);
        self.doc.close_block("ParagraphStyleRange");
    }

    /// Runs of characters, each on its own lines.
    fn inlines(&mut self, styles: &Styles, identifier: &str, inlines: &[Inline]) {
        for inline in merged(inlines) {
            self.doc.fresh_line();
            self.inline(styles, identifier, &inline);
            self.doc.fresh_line();
        }
    }

    fn inline(&mut self, styles: &Styles, identifier: &str, inline: &Inline) {
        let mut nested = |name: &str, children: &[Inline]| {
            self.inlines(&with(styles, name), identifier, children);
        };
        match inline {
            Inline::Str(text) => self.characters(styles, identifier, text),
            Inline::Space | Inline::SoftBreak => self.characters(styles, identifier, " "),
            Inline::LineBreak => self.characters(styles, identifier, "\u{2028}"),
            Inline::Emph(children) => nested("Italic", children),
            Inline::Underline(children) => nested("Underline", children),
            Inline::Strong(children) => nested("Bold", children),
            Inline::Strikeout(children) => nested("Strikeout", children),
            Inline::Superscript(children) => nested("Superscript", children),
            Inline::Subscript(children) => nested("Subscript", children),
            Inline::SmallCaps(children) => nested("SmallCaps", children),
            Inline::Cite(_, children) => nested("Cite", children),
            Inline::Quoted(kind, children) => {
                let (open, close) = quotation_marks(*kind);
                let mut quoted = vec![Inline::Str(open.into())];
                quoted.extend_from_slice(children);
                quoted.push(Inline::Str(close.into()));
                self.inlines(styles, identifier, &quoted);
            }
            Inline::Code(_, text) => self.characters(&with(styles, "Code"), identifier, text),
            Inline::Math(kind, source) => match crate::texmath::tex_to_inlines(source) {
                Ok(inlines) => {
                    for inline in &inlines {
                        let empty = self.doc.nested();
                        let outer = std::mem::replace(&mut self.doc, empty);
                        self.inline(styles, identifier, inline);
                        let inner = std::mem::replace(&mut self.doc, outer);
                        self.doc.append(inner);
                    }
                }
                Err(_) => {
                    let delimiter = match kind {
                        MathType::InlineMath => "$",
                        MathType::DisplayMath => "$$",
                    };
                    self.characters(
                        styles,
                        identifier,
                        &format!("{delimiter}{source}{delimiter}"),
                    );
                }
            },
            Inline::RawInline(format, markup) => {
                if format == "icml" {
                    self.doc.raw(markup);
                }
            }
            Inline::Link(_, children, target) => self.link(styles, identifier, children, target),
            Inline::Image(attr, _, target) => self.image(styles, attr, target),
            Inline::Note(blocks) => self.footnote(styles, blocks),
            Inline::Span(attr, children) => {
                let styles = match key_value(attr, "custom-style") {
                    Some(name) => with(styles, name),
                    None => styles.clone(),
                };
                self.inlines(&styles, &attr.identifier, children);
            }
        }
    }

    fn character_attributes(&mut self, styles: &Styles) -> Attributes {
        let mut names: Vec<&str> = styles.iter().map(String::as_str).collect();
        names.sort_unstable();
        names.dedup();
        let name = names.join(" ");
        let applied = if name.is_empty() {
            NORMAL_CHARACTER.to_owned()
        } else {
            format!("CharacterStyle/{name}")
        };
        if !name.is_empty() {
            self.character_styles.insert(name);
        }
        vec![attribute("AppliedCharacterStyle", applied)]
    }

    fn characters(&mut self, styles: &Styles, identifier: &str, text: &str) {
        let attributes = self.character_attributes(styles);
        self.doc.open_block("CharacterStyleRange", &attributes);
        if text.is_empty() {
            self.doc.close_block("CharacterStyleRange");
            return;
        }
        if !identifier.is_empty() {
            self.doc.empty(
                "HyperlinkTextDestination",
                &[
                    attribute(
                        "Self",
                        format!(
                            "HyperlinkTextDestination/#{}",
                            xml_id(identifier).replace(' ', "-")
                        ),
                    ),
                    attribute("Name", "Destination"),
                    attribute("DestinationUniqueKey", "1"),
                ],
            );
            self.doc.fresh_line();
        }
        self.doc.open("Content", &[]);
        self.doc
            .verbatim(&crate::xml_doc::escape(text).replace('\u{2028}', "&#x2028;"));
        self.doc.close("Content");
        self.doc.close_block("CharacterStyleRange");
    }

    fn link(&mut self, styles: &Styles, identifier: &str, label: &[Inline], target: &Target) {
        let empty = self.doc.nested();
        let outer = std::mem::replace(&mut self.doc, empty);
        self.inlines(&with(styles, "Link"), identifier, label);
        let label = std::mem::replace(&mut self.doc, outer);
        // Links are numbered after the ones in their own notes.
        self.links += 1;
        self.hyperlinks.push(Hyperlink {
            number: self.links,
            url: match target.url.strip_prefix('#') {
                Some(fragment) => format!("#{}", xml_id(fragment)),
                None => target.url.clone(),
            },
        });
        self.doc.open_block(
            "HyperlinkTextSource",
            &[
                attribute("Self", format!("htss-{}", self.links)),
                attribute("Name", target.title.as_str()),
                attribute("Hidden", "false"),
            ],
        );
        self.doc.append(label);
        self.doc.close_block("HyperlinkTextSource");
    }

    fn footnote(&mut self, styles: &Styles, blocks: &[Block]) {
        self.doc.open_block(
            "CharacterStyleRange",
            &[
                attribute("AppliedCharacterStyle", NORMAL_CHARACTER),
                attribute("Position", "Superscript"),
            ],
        );
        self.doc.open_block("Footnote", &[]);
        self.doc.open_block("ParagraphStyleRange", &[]);
        self.doc.open_block("CharacterStyleRange", &[]);
        self.doc.raw("<Content><?ACE 4?></Content>");
        self.doc.close_block("CharacterStyleRange");
        self.doc.close_block("ParagraphStyleRange");
        self.doc.fresh_line();
        let blocks: Vec<Block> = blocks
            .iter()
            .map(|block| match block {
                Block::Para(inlines) => Block::Para(tabbed(inlines)),
                other => other.clone(),
            })
            .collect();
        // Block errors are table limits, which the table reports when it is
        // written at block level.
        let _ = self.blocks(&with(styles, "Footnote"), &blocks);
        self.doc.close_block("Footnote");
        self.doc.close_block("CharacterStyleRange");
    }

    fn image(&mut self, styles: &Styles, attr: &Attr, target: &Target) {
        let (width, height) = self.image_size(&target.url);
        let ratio = width / height;
        let desired = |name| key_value(attr, name).and_then(points);
        let (shown_width, shown_height) = match (desired("width"), desired("height")) {
            (Some(width), Some(height)) => (width, height),
            (Some(width), None) => (width, width / ratio),
            (None, Some(height)) => (height * ratio, height),
            (None, None) => (width, height),
        };
        let half_width = short_decimal(width / 2.0);
        let half_height = short_decimal(height / 2.0);
        let scale = format!(
            "{} 0 0 {}",
            short_decimal(shown_width / width),
            short_decimal(shown_height / height)
        );
        let source = if has_scheme(&target.url) {
            target.url.clone()
        } else {
            format!("file:{}", target.url)
        };
        let attributes = self.character_attributes(styles);
        if styles.is_empty() {
            self.character_styles.insert(String::new());
        }
        self.doc.open_block("CharacterStyleRange", &attributes);
        self.doc.open_block(
            "Rectangle",
            &[
                attribute("Self", "uec"),
                attribute("StrokeWeight", "0"),
                attribute(
                    "ItemTransform",
                    format!("{scale} {half_width} -{half_height}"),
                ),
            ],
        );
        self.doc.open_block("Properties", &[]);
        self.doc.open_block("PathGeometry", &[]);
        self.doc
            .open_block("GeometryPathType", &[attribute("PathOpen", "false")]);
        self.doc.open_block("PathPointArray", &[]);
        for (horizontal, vertical) in [("-", "-"), ("-", ""), ("", ""), ("", "-")] {
            let point = format!("{horizontal}{half_width} {vertical}{half_height}");
            self.doc.empty(
                "PathPointType",
                &["Anchor", "LeftDirection", "RightDirection"]
                    .map(|name| attribute(name, point.as_str())),
            );
            self.doc.fresh_line();
        }
        for tag in [
            "PathPointArray",
            "GeometryPathType",
            "PathGeometry",
            "Properties",
        ] {
            self.doc.close_block(tag);
        }
        self.doc.fresh_line();
        self.doc.open_block(
            "Image",
            &[
                attribute("Self", "ue6"),
                attribute(
                    "ItemTransform",
                    format!("{scale} -{half_width} -{half_height}"),
                ),
            ],
        );
        self.doc.open_block("Properties", &[]);
        self.doc
            .open_block("Profile", &[attribute("type", "string")]);
        self.doc.raw("$ID/Embedded");
        self.doc.close_block("Profile");
        self.doc.fresh_line();
        self.doc.empty(
            "GraphicBounds",
            &[
                attribute("Left", "0"),
                attribute("Top", "0"),
                attribute("Right", short_decimal(width * width / shown_width)),
                attribute("Bottom", short_decimal(height * height / shown_height)),
            ],
        );
        self.doc.close_block("Properties");
        self.doc.fresh_line();
        self.doc.empty(
            "Link",
            &[
                attribute("Self", "ueb"),
                attribute("LinkResourceURI", source),
            ],
        );
        self.doc.close_block("Image");
        self.doc.close_block("Rectangle");
        self.doc.close_block("CharacterStyleRange");
    }

    /// Natural size in points, or a stand-in for images that are unavailable.
    fn image_size(&mut self, url: &str) -> (f64, f64) {
        if let Some(size) = self.image_sizes.get(url) {
            return *size;
        }
        let size = match stored(self.document, url) {
            Some(asset) => natural_size(&asset.bytes),
            None => match self.context.resolve(url) {
                Ok(ResolvedResource::Embedded { asset, .. }) => natural_size(&asset.bytes),
                _ => None,
            },
        }
        .filter(|(width, height)| *width > 0.0 && *height > 0.0)
        .unwrap_or((300.0, 200.0));
        self.image_sizes.insert(url.to_owned(), size);
        size
    }

    fn standalone(&self, body: &str, options: &FormatOptions) -> String {
        let mut doc = XmlDoc::new(options);
        doc.raw("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<?aid style=\"50\" type=\"snippet\" readerVersion=\"6.0\" featureSet=\"513\" product=\"8.0(370)\" ?>\n<?aid SnippetType=\"InCopyInterchange\"?>\n");
        doc.open_block(
            "Document",
            &[
                attribute("DOMVersion", "8.0"),
                attribute("Self", "pandoc_doc"),
            ],
        );
        doc.indent();
        doc.open_block(
            "RootCharacterStyleGroup",
            &[attribute("Self", "pandoc_character_styles")],
        );
        doc.empty(
            "CharacterStyle",
            &[
                attribute("Self", NORMAL_CHARACTER),
                attribute("Name", "Default"),
            ],
        );
        for name in &self.character_styles {
            doc.fresh_line();
            character_style(&mut doc, name);
        }
        if self.character_styles.is_empty() {
            blank_line(&mut doc, 6);
        }
        doc.close_block("RootCharacterStyleGroup");
        doc.fresh_line();
        doc.open_block(
            "RootParagraphStyleGroup",
            &[attribute("Self", "pandoc_paragraph_styles")],
        );
        doc.raw("<ParagraphStyle Self=\"$ID/NormalParagraphStyle\" Name=\"$ID/NormalParagraphStyle\"\n    SpaceBefore=\"6\" SpaceAfter=\"6\"> <!-- paragraph spacing -->\n  <Properties>\n    <TabList type=\"list\">\n      <ListItem type=\"record\">\n        <Alignment type=\"enumeration\">LeftAlign</Alignment>\n        <AlignmentCharacter type=\"string\">.</AlignmentCharacter>\n        <Leader type=\"string\"></Leader>\n        <Position type=\"unit\">10</Position> <!-- first tab stop -->\n      </ListItem>\n    </TabList>\n  </Properties>\n</ParagraphStyle>");
        for name in &self.paragraph_styles {
            doc.fresh_line();
            paragraph_style(&mut doc, name);
        }
        if self.paragraph_styles.is_empty() {
            blank_line(&mut doc, 6);
        }
        doc.close_block("RootParagraphStyleGroup");
        doc.fresh_line();
        doc.raw("<RootTableStyleGroup Self=\"pandoc_table_styles\">\n  <TableStyle Self=\"TableStyle/Table\" Name=\"Table\" />\n</RootTableStyleGroup>\n<RootCellStyleGroup Self=\"pandoc_cell_styles\">\n  <CellStyle Self=\"CellStyle/Cell\" AppliedParagraphStyle=\"ParagraphStyle/$ID/[No paragraph style]\" Name=\"Cell\" />\n</RootCellStyleGroup>\n");
        doc.dedent();
        doc.raw("<Story Self=\"pandoc_story\"\n    TrackChanges=\"false\"\n    StoryTitle=\"\"\n    AppliedTOCStyle=\"n\"\n    AppliedNamedGrid=\"n\" >\n  <StoryPreference OpticalMarginAlignment=\"true\" OpticalMarginSize=\"12\" />\n\n");
        doc.flush_start();
        doc.raw(
            "<!-- body needs to be non-indented, otherwise code blocks are indented too far -->\n",
        );
        doc.raw(body.strip_suffix('\n').unwrap_or(body));
        doc.raw("\n");
        doc.raw("\n");
        doc.flush_end();
        doc.raw("</Story>");
        for link in self.hyperlinks.iter().rev() {
            doc.fresh_line();
            hyperlink(&mut doc, link);
        }
        if self.hyperlinks.is_empty() {
            blank_line(&mut doc, 2);
        }
        doc.close_block("Document");
        doc.render()
    }
}

/// The template indents its parts even when they are empty.
fn blank_line(doc: &mut XmlDoc, width: usize) {
    doc.fresh_line();
    doc.flush_start();
    doc.raw(&" ".repeat(width));
    doc.flush_end();
}

fn hyperlink(doc: &mut XmlDoc, link: &Hyperlink) {
    let destination = if link.url.starts_with('#') {
        format!("HyperlinkTextDestination/{}", link.url.replace(':', "%3a"))
    } else {
        // InDesign does not accept colons in this name.
        let name = format!("HyperlinkURLDestination/{}", link.url.replace(':', "%3a"));
        doc.empty(
            "HyperlinkURLDestination",
            &[
                attribute("Self", name.as_str()),
                attribute("Name", "link"),
                attribute("DestinationURL", link.url.as_str()),
                attribute("DestinationUniqueKey", "1"),
            ],
        );
        doc.fresh_line();
        name
    };
    doc.open_block(
        "Hyperlink",
        &[
            attribute("Self", format!("uf-{}", link.number)),
            attribute("Name", link.url.as_str()),
            attribute("Source", format!("htss-{}", link.number)),
            attribute("Visible", "false"),
            attribute("DestinationUniqueKey", "1"),
        ],
    );
    doc.open_block("Properties", &[]);
    doc.element_text("BorderColor", &[attribute("type", "enumeration")], "Black");
    doc.fresh_line();
    doc.element_text("Destination", &[attribute("type", "object")], &destination);
    doc.close_block("Properties");
    doc.close_block("Hyperlink");
}

fn based_on(doc: &mut XmlDoc, style: &str) {
    doc.element_text("BasedOn", &[attribute("type", "object")], style);
}

fn applied_code_font(doc: &mut XmlDoc) {
    doc.fresh_line();
    doc.element_text("AppliedFont", &[attribute("type", "string")], "Courier New");
}

fn character_style(doc: &mut XmlDoc, name: &str) {
    let mut attributes = vec![
        attribute("Self", format!("CharacterStyle/{name}")),
        attribute("Name", name),
    ];
    let font_style = match (name.contains("Bold"), name.contains("Italic")) {
        (true, true) => Some("Bold Italic"),
        (true, false) => Some("Bold"),
        (false, true) => Some("Italic"),
        (false, false) => None,
    };
    attributes.extend(font_style.map(|style| attribute("FontStyle", style)));
    for (part, name, value) in [
        ("Strikeout", "StrikeThru", "true"),
        ("Superscript", "Position", "Superscript"),
        ("Subscript", "Position", "Subscript"),
        ("SmallCaps", "Capitalization", "SmallCaps"),
    ] {
        if attributes[1].1.contains(part) {
            attributes.push(attribute(name, value));
        }
    }
    doc.open_block("CharacterStyle", &attributes);
    doc.open_block("Properties", &[]);
    based_on(doc, NORMAL_CHARACTER);
    if name.contains("Code") {
        applied_code_font(doc);
    }
    doc.close_block("Properties");
    doc.close_block("CharacterStyle");
}

/// Properties of a paragraph style follow from the names it is made of.
fn paragraph_style(doc: &mut XmlDoc, name: &str) {
    let count = |part: &str| name.matches(part).count();
    let (bullet_lists, numbered_lists) = (count("BulList"), count("NumList"));
    let lists = bullet_lists + numbered_lists;
    let is_numbered = match (name.rfind("BulList"), name.rfind("NumList")) {
        (Some(bullet), Some(number)) => number > bullet,
        (None, Some(_)) => true,
        _ => false,
    };
    let is_bulleted = bullet_lists > 0 && !is_numbered;
    let starts_item = !name.contains("subParagraph");
    let mut attributes = vec![
        attribute("Self", format!("ParagraphStyle/{name}")),
        attribute("Name", name),
    ];
    if is_numbered {
        attributes.push(attribute("NumberingExpression", "^#.^t"));
        attributes.push(attribute("NumberingLevel", numbered_lists.to_string()));
    }
    if starts_item && lists > 0 {
        let kind = if is_numbered {
            "NumberedList"
        } else {
            "BulletList"
        };
        attributes.push(attribute("BulletsAndNumberingListType", kind));
    }
    let nesting = lists + 2 * (count("Blockquote") + count("DefListDef"));
    attributes.push(attribute(
        "LeftIndent",
        (10 * nesting.saturating_sub(1)).to_string(),
    ));
    let is_term = name.contains("DefListTerm");
    if is_term {
        attributes.push(attribute("BulletsAndNumberingListType", "BulletList"));
    }
    if is_term || name.contains("TableHeader") {
        attributes.push(attribute("FontStyle", "Bold"));
    }
    for alignment in ["LeftAlign", "RightAlign", "CenterAlign"] {
        if name.contains(alignment) {
            attributes.push(attribute("Justification", alignment));
            break;
        }
    }
    for (heading, size) in [
        ("Header1", "36"),
        ("Header2", "30"),
        ("Header3", "24"),
        ("Header4", "18"),
        ("Header5", "14"),
    ] {
        if name.contains(heading) {
            attributes.push(attribute("PointSize", size));
            break;
        }
    }
    doc.open_block("ParagraphStyle", &attributes);
    doc.open_block("Properties", &[]);
    based_on(doc, "$ID/NormalParagraphStyle");
    if name.contains("CodeBlock") {
        applied_code_font(doc);
    }
    if is_bulleted {
        doc.fresh_line();
        doc.raw(&format!("<TabList type=\"list\">\n  <ListItem type=\"record\">\n    <Alignment type=\"enumeration\">LeftAlign</Alignment>\n    <AlignmentCharacter type=\"string\">.</AlignmentCharacter>\n    <Leader type=\"string\" />\n    <Position type=\"unit\">{}</Position>\n  </ListItem>\n</TabList>", 10 * lists));
    }
    if is_numbered {
        for (style, format) in [
            ("lowerRoman", "i, ii, iii, iv..."),
            ("upperRoman", "I, II, III, IV..."),
            ("lowerAlpha", "a, b, c, d..."),
            ("upperAlpha", "A, B, C, D..."),
        ] {
            if name.contains(style) {
                doc.fresh_line();
                doc.element_text("NumberingFormat", &[attribute("type", "string")], format);
                break;
            }
        }
    }
    doc.close_block("Properties");
    doc.close_block("ParagraphStyle");
}

fn tabbed(inlines: &[Inline]) -> Vec<Inline> {
    let mut tabbed = vec![Inline::Str("\t".into())];
    tabbed.extend_from_slice(inlines);
    tabbed
}

/// Whether a block leaves nothing in the output.
fn is_blank(block: &Block) -> bool {
    match block {
        Block::HorizontalRule => true,
        Block::RawBlock(format, markup) => format != "icml" || markup.is_empty(),
        Block::BlockQuote(children) | Block::Div(_, children) => children.iter().all(is_blank),
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter().flatten().all(is_blank)
        }
        Block::DefinitionList(items) => items.is_empty(),
        Block::Figure(_, caption, content) => content.iter().chain(&caption.long).all(is_blank),
        _ => false,
    }
}

/// Join neighbouring words and spaces into single strings.
fn merged(inlines: &[Inline]) -> Vec<Inline> {
    let mut output: Vec<Inline> = Vec::new();
    for inline in inlines {
        let text = match inline {
            Inline::Str(text) => text.as_str(),
            Inline::Space | Inline::SoftBreak => " ",
            other => {
                output.push(other.clone());
                continue;
            }
        };
        if let Some(Inline::Str(previous)) = output.last_mut() {
            previous.push_str(text);
        } else {
            output.push(Inline::Str(text.to_owned()));
        }
    }
    output
}

fn has_scheme(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme.starts_with(|first: char| first.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || "+-.".contains(character))
    })
}

/// A dimension in points; percentages have no fixed size.
fn points(value: &str) -> Option<f64> {
    let (number, unit) = parse_dimension(value)?;
    let per_unit = match unit {
        "" | "px" => return Some(number.trunc() * 72.0 / 96.0),
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "pt" => 1.0,
        "pc" => 12.0,
        "em" => 72.0 * 11.0 / 64.0,
        _ => return None,
    };
    Some(number * per_unit)
}

/// Size of a PNG, GIF or JPEG image in points.
fn natural_size(bytes: &[u8]) -> Option<(f64, f64)> {
    let big_endian = |start: usize, length: usize| -> Option<f64> {
        let digits = bytes.get(start..start.checked_add(length)?)?;
        Some(
            digits
                .iter()
                .fold(0.0, |value, digit| value * 256.0 + f64::from(*digit)),
        )
    };
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let (width, height) = (big_endian(16, 4)?, big_endian(20, 4)?);
        let mut resolution = (72.0, 72.0);
        let mut chunk = 8usize;
        while let Some(length) = big_endian(chunk, 4) {
            let kind = bytes.get(chunk + 4..chunk + 8)?;
            if kind == b"pHYs" && bytes.get(chunk + 16) == Some(&1) {
                let per_inch = |start| Some((big_endian(start, 4)? * 0.0254).trunc());
                resolution = (per_inch(chunk + 8)?, per_inch(chunk + 12)?);
            }
            if kind == b"IDAT" {
                break;
            }
            chunk = chunk.checked_add(length as usize)?.checked_add(12)?;
        }
        return Some((
            width * 72.0 / resolution.0.max(1.0),
            height * 72.0 / resolution.1.max(1.0),
        ));
    }
    if bytes.starts_with(b"GIF8") {
        let side = |start: usize| {
            Some(f64::from(u16::from_le_bytes([
                *bytes.get(start)?,
                *bytes.get(start + 1)?,
            ])))
        };
        return Some((side(6)?, side(8)?));
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        let mut segment = 2usize;
        let mut resolution = (72.0, 72.0);
        while bytes.get(segment) == Some(&0xff) {
            let marker = *bytes.get(segment + 1)?;
            if marker == 0xe0 && bytes.get(segment + 4..segment + 8) == Some(b"JFIF") {
                let per_inch = match bytes.get(segment + 11) {
                    Some(1) => 1.0,
                    Some(2) => 2.54,
                    _ => 0.0,
                };
                if per_inch > 0.0 {
                    resolution = (
                        (big_endian(segment + 12, 2)? * per_inch).trunc().max(1.0),
                        (big_endian(segment + 14, 2)? * per_inch).trunc().max(1.0),
                    );
                }
            }
            if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
                return Some((
                    big_endian(segment + 7, 2)? * 72.0 / resolution.0,
                    big_endian(segment + 5, 2)? * 72.0 / resolution.1,
                ));
            }
            segment = segment.checked_add(2 + big_endian(segment + 2, 2)? as usize)?;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::ArtifactSink;
    use std::io;

    #[derive(Default)]
    struct Sink {
        writes: usize,
        text: String,
    }

    impl ArtifactSink for Sink {
        fn write_main(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.text.push_str(&String::from_utf8_lossy(bytes));
            self.writes += 1;
            Ok(())
        }

        fn write_named(&mut self, _name: &str, _bytes: &[u8]) -> io::Result<()> {
            Ok(())
        }
    }

    fn written(inline: Inline) -> usize {
        let document = Document {
            blocks: vec![Block::Para(vec![inline])],
            ..Document::empty()
        };
        let mut sink = Sink::default();
        IcmlWriter
            .write(
                &document,
                &FormatOptions::default(),
                &mut ConversionContext::new(folio_core::resource::ResourceOptions {
                    input_base: std::path::PathBuf::from("."),
                    allowed_roots: Vec::new(),
                    search_paths: Vec::new(),
                    quotas: Default::default(),
                    source: None,
                })
                .unwrap(),
                &mut sink,
            )
            .unwrap();
        assert!(!sink.text.contains('\u{1}'));
        sink.writes
    }

    #[test]
    fn drops_forbidden_xml_character_in_text() {
        assert_eq!(written(Inline::Str("bad\u{1}text".to_owned())), 1);
    }

    #[test]
    fn drops_forbidden_xml_character_in_url_attribute() {
        assert_eq!(
            written(Inline::Link(
                folio_core::model::Attr::empty(),
                vec![Inline::Str("link".to_owned())],
                folio_core::model::Target {
                    url: "https://example.org/\u{1}".to_owned(),
                    title: String::new(),
                },
            )),
            1
        );
    }
}
