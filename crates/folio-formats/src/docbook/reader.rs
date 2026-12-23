//! DocBook 4 and 5 input.

use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tab_options::normalize_source;
use crate::xml_tree::{
    Content, Element, Inlines, MATHML, MAX_XML_BYTES, parse_with_html_entities, trimmed, words,
};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, ListAttributes,
    ListNumberDelimiter, ListNumberStyle, MathType, MetaValue, QuoteType, Row, Table, TableBody,
    TableFoot, TableHead, Target,
};
use folio_core::resource::ConversionContext;
use std::collections::{BTreeMap, HashMap};

/// Most cells a table may have after its rows are filled up.
const MAX_TABLE_CELLS: usize = 4_000_000;

#[derive(Clone, Copy, Debug, Default)]
pub struct DocBookReader;

impl Reader for DocBookReader {
    fn supports_extension(&self, name: &str) -> bool {
        matches!(name, "xml" | "dbk")
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let source = std::str::from_utf8(source).map_err(|e| error(e.to_string()))?;
        let source = normalize_source(
            source,
            options.tab_stop.unwrap_or(4),
            options.preserve_tabs,
            "docbook",
            MAX_XML_BYTES,
        )
        .map_err(error)?;
        let content =
            parse_with_html_entities(&source, context.validation_limits()).map_err(error)?;
        let mut identified = HashMap::new();
        for child in &content {
            if let Content::Element(element) = child {
                index_identifiers(element, &mut identified);
            }
        }
        let mut reader = DocBook {
            identified,
            metadata: BTreeMap::new(),
            is_book: false,
            level: 0,
            quote: QuoteType::DoubleQuote,
            error: None,
        };
        let mut blocks = Vec::new();
        for child in &content {
            blocks.extend(reader.block(child));
        }
        if let Some(message) = reader.error {
            return Err(error(message));
        }
        // Parts are above level one, so everything moves down below them.
        let shallowest = shallowest_heading(&blocks);
        if shallowest < 1 {
            shift_headings(&mut blocks, 1 - shallowest);
        }
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        document.metadata = reader.metadata;
        document.blocks = blocks;
        crate::xml_tree::load_images(&mut document, context);
        Ok(document)
    }
}

fn error(message: impl Into<String>) -> FormatError {
    FormatError::new("docbook", message)
}

fn index_identifiers<'a>(element: &'a Element, identified: &mut HashMap<&'a str, &'a Element>) {
    if let Some(identifier) = element.attribute("id") {
        identified.entry(identifier).or_insert(element);
    }
    for child in element.elements() {
        index_identifiers(child, identified);
    }
}

fn shallowest_heading(blocks: &[Block]) -> i64 {
    blocks
        .iter()
        .map(|block| match block {
            Block::Header(level, _, _) => *level,
            Block::Div(_, children) | Block::BlockQuote(children) => shallowest_heading(children),
            _ => 1,
        })
        .min()
        .unwrap_or(1)
}

fn shift_headings(blocks: &mut [Block], by: i64) {
    for block in blocks {
        match block {
            Block::Header(level, _, _) => *level += by,
            Block::Div(_, children) | Block::BlockQuote(children) => shift_headings(children, by),
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                items.iter_mut().for_each(|item| shift_headings(item, by));
            }
            Block::DefinitionList(items) => items
                .iter_mut()
                .flat_map(|(_, definitions)| definitions)
                .for_each(|definition| shift_headings(definition, by)),
            _ => {}
        }
    }
}

struct DocBook<'a> {
    identified: HashMap<&'a str, &'a Element>,
    metadata: BTreeMap<String, MetaValue>,
    is_book: bool,
    /// Level of the enclosing section.
    level: i64,
    quote: QuoteType,
    error: Option<String>,
}

fn identifier_attr(element: &Element) -> Attr {
    Attr {
        identifier: element.value("id").to_owned(),
        ..Attr::empty()
    }
}

fn class_attr(element: &Element, class: &str) -> Attr {
    Attr {
        classes: vec![class.to_owned()],
        ..identifier_attr(element)
    }
}

/// The element's title, which may be in its metadata.
fn title_element(element: &Element) -> Option<&Element> {
    element.child("title").or_else(|| {
        element
            .elements()
            .find(|child| is_metadata(&child.name))
            .and_then(|info| info.child("title"))
    })
}

fn is_metadata(name: &str) -> bool {
    name == "info" || name.ends_with("info")
}

/// Elements that interrupt a paragraph they appear in.
fn is_block(name: &str) -> bool {
    matches!(
        name,
        "toc"
            | "index"
            | "para"
            | "formalpara"
            | "simpara"
            | "ackno"
            | "epigraph"
            | "blockquote"
            | "bibliography"
            | "bibliodiv"
            | "biblioentry"
            | "bibliomixed"
            | "glosssee"
            | "glossseealso"
            | "glossary"
            | "glossdiv"
            | "glosslist"
            | "chapter"
            | "appendix"
            | "preface"
            | "bridgehead"
            | "sect1"
            | "sect2"
            | "sect3"
            | "sect4"
            | "sect5"
            | "section"
            | "simplesect"
            | "refsect1"
            | "refsect2"
            | "refsect3"
            | "refsection"
            | "important"
            | "caution"
            | "note"
            | "tip"
            | "warning"
            | "danger"
            | "area"
            | "areaset"
            | "areaspec"
            | "qandadiv"
            | "question"
            | "answer"
            | "abstract"
            | "calloutlist"
            | "itemizedlist"
            | "orderedlist"
            | "variablelist"
            | "procedure"
            | "mediaobject"
            | "figure"
            | "informalfigure"
            | "informaltable"
            | "table"
            | "informalexample"
            | "example"
            | "linegroup"
            | "literallayout"
            | "programlisting"
            | "screen"
            | "info"
            | "title"
            | "subtitle"
            | "part"
    )
}

/// Attributes that are kept on whatever the element becomes.
fn kept_attributes(element: &Element) -> Vec<(String, String)> {
    let mut kept: Vec<(String, String)> = element
        .attributes
        .iter()
        .filter(|(name, _)| name == "role")
        .cloned()
        .collect();
    if let Some(short) = element.child("titleabbrev") {
        kept.push(("titleabbrev".into(), short.text()));
    }
    kept
}

fn wrapper(kept: &[(String, String)]) -> Attr {
    let mut key_values = vec![("wrapper".to_owned(), "1".to_owned())];
    key_values.extend_from_slice(kept);
    Attr {
        key_values,
        ..Attr::empty()
    }
}

impl DocBook<'_> {
    fn content_blocks(&mut self, element: &Element) -> Vec<Block> {
        element
            .children
            .iter()
            .flat_map(|child| self.block(child))
            .collect()
    }

    fn block(&mut self, content: &Content) -> Vec<Block> {
        let element = match content {
            Content::Text(text) => {
                let text = trimmed(words(text));
                return if text.is_empty() {
                    Vec::new()
                } else {
                    vec![Block::Plain(text)]
                };
            }
            Content::Element(element) => element,
        };
        let mut blocks = self.element_blocks(element);
        let kept = kept_attributes(element);
        if !kept.is_empty() {
            let is_section = matches!(blocks.first(), Some(Block::Header(..)));
            for (index, block) in blocks.iter_mut().enumerate() {
                if is_section && index > 0 {
                    break;
                }
                match block {
                    Block::Div(attr, _) | Block::Header(_, attr, _) | Block::CodeBlock(attr, _) => {
                        attr.key_values.extend_from_slice(&kept);
                    }
                    Block::Table(table) => table.attr.key_values.extend_from_slice(&kept),
                    other => {
                        let inner = std::mem::replace(other, Block::HorizontalRule);
                        *other = Block::Div(wrapper(&kept), vec![inner]);
                    }
                }
            }
        }
        blocks
    }

    fn element_blocks(&mut self, element: &Element) -> Vec<Block> {
        let name = element.name.as_str();
        match name {
            "toc" | "index" | "area" | "areaset" | "areaspec" | "title" | "subtitle"
            | "titleabbrev" | "caption" | "attribution" | "authorinitials" | "graphic" => {
                Vec::new()
            }
            "para" | "simpara" | "ackno" | "biblioentry" | "bibliomixed" => {
                self.mixed(element, Block::Para)
            }
            "formalpara" => self.titled_division(element, "formalpara", false),
            "important" | "caution" | "note" | "tip" | "warning" | "danger" => {
                self.titled_division(element, name, true)
            }
            "sidebar" | "example" | "informalexample" => self.titled_division(element, name, false),
            "blockquote" | "epigraph" => self.quotation(element),
            "abstract" => {
                let content = self.content_blocks(element);
                self.metadata
                    .insert("abstract".into(), MetaValue::Blocks(content.clone()));
                vec![Block::BlockQuote(content)]
            }
            "bibliography" | "glossary" | "appendix" | "preface" => self.section(element, 0),
            "chapter" => {
                self.is_book = true;
                self.section(element, 0)
            }
            "part" => {
                self.is_book = true;
                self.section(element, -1)
            }
            "sect1" | "refsect1" | "bibliodiv" | "qandadiv" => self.section(element, 1),
            "sect2" | "refsect2" => self.section(element, 2),
            "sect3" | "refsect3" => self.section(element, 3),
            "sect4" => self.section(element, 4),
            "sect5" => self.section(element, 5),
            "section" | "refsection" => self.nested_section(element, false),
            "simplesect" => self.nested_section(element, true),
            "bridgehead" => {
                let title = trimmed(self.content_inlines(element));
                vec![Block::Para(vec![Inline::Strong(title)])]
            }
            "glosssee" | "glossseealso" => {
                let mut inlines = Inlines::from(words(if name == "glosssee" {
                    "See "
                } else {
                    "See also "
                }));
                inlines.extend(self.content_inlines(element));
                inlines.push(Inline::Str(".".into()));
                vec![Block::Para(inlines.0)]
            }
            "glossdiv" | "glosslist" => {
                let entries = element
                    .named("glossentry")
                    .map(|entry| {
                        let term = entry
                            .child("glossterm")
                            .map(|term| trimmed(self.content_inlines(term)))
                            .unwrap_or_default();
                        let definitions = entry
                            .named("glossdef")
                            .map(|definition| self.content_blocks(definition))
                            .collect();
                        (term, definitions)
                    })
                    .collect();
                vec![Block::DefinitionList(entries)]
            }
            "question" | "answer" => self.question(element),
            "calloutlist" => {
                let items = self.items(element, "callout");
                self.titled(element, Block::BulletList(items))
            }
            "itemizedlist" => {
                let items = self.items(element, "listitem");
                self.titled(element, Block::BulletList(items))
            }
            "orderedlist" => {
                let style = match element.value("numeration") {
                    "loweralpha" => ListNumberStyle::LowerAlpha,
                    "upperalpha" => ListNumberStyle::UpperAlpha,
                    "lowerroman" => ListNumberStyle::LowerRoman,
                    "upperroman" => ListNumberStyle::UpperRoman,
                    _ => ListNumberStyle::Decimal,
                };
                let attributes = ListAttributes {
                    start: element.value("startingnumber").trim().parse().unwrap_or(1),
                    style,
                    delimiter: ListNumberDelimiter::DefaultDelim,
                };
                let items = self.items(element, "listitem");
                self.titled(element, Block::OrderedList(attributes, items))
            }
            "procedure" | "substeps" => vec![Block::OrderedList(
                ListAttributes {
                    start: 1,
                    style: ListNumberStyle::DefaultStyle,
                    delimiter: ListNumberDelimiter::DefaultDelim,
                },
                self.items(element, "step"),
            )],
            "variablelist" => {
                let entries = element
                    .named("varlistentry")
                    .map(|entry| self.definition(entry))
                    .collect();
                vec![Block::DefinitionList(entries)]
            }
            "mediaobject" => {
                let image = self.image(element);
                vec![Block::Para(vec![image])]
            }
            "figure" | "informalfigure" => vec![self.figure(element)],
            "table" | "informaltable" => self.table(element),
            "informalequation" => {
                let content = self.equations(element, MathType::DisplayMath);
                vec![Block::Div(
                    class_attr(element, "informalequation"),
                    vec![Block::Para(content)],
                )]
            }
            "equation" => vec![Block::Para(self.equations(element, MathType::DisplayMath))],
            "literallayout" if element.value("class") != "monospaced" => {
                vec![Block::LineBlock(self.lines(element))]
            }
            "programlisting" | "screen" | "literallayout" => vec![code_block(element)],
            "linegroup" => {
                let lines = element
                    .named("line")
                    .map(|line| self.content_inlines(line))
                    .collect();
                vec![Block::LineBlock(lines)]
            }
            "article" | "book" | "set" => {
                self.is_book |= name == "book";
                // Fields inside an info element take precedence.
                for info in [false, true] {
                    for child in element.elements() {
                        if is_metadata(&child.name) == info {
                            self.metadata_field(child);
                        }
                    }
                }
                self.content_blocks(element)
            }
            _ if is_metadata(name) => Vec::new(),
            _ => self.content_blocks(element),
        }
    }

    /// Content in which runs of inlines become paragraphs between blocks.
    fn mixed(&mut self, element: &Element, wrap: fn(Vec<Inline>) -> Block) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut run = Inlines::default();
        for child in &element.children {
            match child {
                Content::Element(element) if is_block(&element.name) => {
                    let text = trimmed(std::mem::take(&mut run).0);
                    if !text.is_empty() {
                        blocks.push(wrap(text));
                    }
                    blocks.extend(self.block(child));
                }
                _ => {
                    let inlines = self.inline(child);
                    run.extend(inlines);
                }
            }
        }
        let text = trimmed(run.0);
        if !text.is_empty() {
            blocks.push(wrap(text));
        }
        blocks
    }

    fn title_division(&mut self, title: Option<&Element>) -> Block {
        let content = title
            .map(|title| self.content_inlines(title))
            .filter(|title| !title.is_empty())
            .map(|title| vec![Block::Plain(title)])
            .unwrap_or_default();
        let attr = Attr {
            classes: vec!["title".into()],
            ..Attr::empty()
        };
        Block::Div(attr, content)
    }

    fn titled_division(
        &mut self,
        element: &Element,
        class: &str,
        always_titled: bool,
    ) -> Vec<Block> {
        let mut blocks = Vec::new();
        let title = title_element(element);
        if title.is_some() || always_titled {
            blocks.push(self.title_division(title));
        }
        blocks.extend(self.content_blocks(element));
        vec![Block::Div(class_attr(element, class), blocks)]
    }

    /// Put a title above a block that cannot hold one.
    fn titled(&mut self, element: &Element, block: Block) -> Vec<Block> {
        match element.child("title") {
            Some(title) => {
                let title = self.title_division(Some(title));
                vec![Block::Div(Attr::empty(), vec![title, block])]
            }
            None => vec![block],
        }
    }

    fn quotation(&mut self, element: &Element) -> Vec<Block> {
        let mut blocks = self.content_blocks(element);
        if element.name == "blockquote"
            && let Some(attribution) = element.child("attribution")
        {
            let mut inlines = Inlines::from(vec![Inline::Str("— ".into())]);
            inlines.extend(self.content_inlines(attribution));
            blocks.push(Block::Para(inlines.0));
        }
        let quotation = Block::BlockQuote(blocks);
        if element.name == "blockquote" {
            self.titled(element, quotation)
        } else {
            vec![quotation]
        }
    }

    fn section(&mut self, element: &Element, position: i64) -> Vec<Block> {
        let level = if self.is_book { position + 1 } else { position };
        let shown = if position == 0 { 1 } else { level };
        self.section_at(element, level, shown, false)
    }

    fn nested_section(&mut self, element: &Element, unnumbered: bool) -> Vec<Block> {
        let level = self.level + 1;
        self.section_at(element, level, level, unnumbered)
    }

    fn section_at(
        &mut self,
        element: &Element,
        level: i64,
        shown: i64,
        unnumbered: bool,
    ) -> Vec<Block> {
        let title = title_element(element)
            .map(|title| trimmed(self.content_inlines(title)))
            .unwrap_or_default();
        let mut attr = identifier_attr(element);
        if unnumbered {
            attr.classes.push("unnumbered".into());
        }
        let outer = std::mem::replace(&mut self.level, level);
        let mut blocks = vec![Block::Header(shown, attr, title)];
        blocks.extend(self.content_blocks(element));
        self.level = outer;
        blocks
    }

    fn question(&mut self, element: &Element) -> Vec<Block> {
        let mut blocks = self.content_blocks(element);
        let label = if element.name == "question" {
            "Q:"
        } else {
            "A:"
        };
        if let Some(Block::Para(inlines)) = blocks.first_mut() {
            let mut labelled = Inlines::from(vec![
                Inline::Strong(vec![Inline::Str(label.into())]),
                Inline::Str(" ".into()),
            ]);
            labelled.extend(std::mem::take(inlines));
            *inlines = labelled.0;
        }
        blocks
    }

    fn items(&mut self, element: &Element, name: &str) -> Vec<Vec<Block>> {
        let compact = element.value("spacing") == "compact";
        element
            .named(name)
            .map(|item| {
                let mut blocks = self.content_blocks(item);
                if compact {
                    for block in &mut blocks {
                        if let Block::Para(inlines) = block {
                            *block = Block::Plain(std::mem::take(inlines));
                        }
                    }
                }
                blocks
            })
            .collect()
    }

    fn definition(&mut self, entry: &Element) -> (Vec<Inline>, Vec<Vec<Block>>) {
        let mut term = Inlines::default();
        for (index, element) in entry.named("term").enumerate() {
            if index > 0 {
                term.push(Inline::Str("; ".into()));
            }
            term.extend(trimmed(self.content_inlines(element)));
        }
        let definitions = entry
            .named("listitem")
            .map(|item| self.content_blocks(item))
            .collect();
        (term.0, definitions)
    }

    fn figure(&mut self, element: &Element) -> Block {
        let caption = element
            .child("title")
            .map(|title| vec![Block::Plain(trimmed(self.content_inlines(title)))])
            .unwrap_or_default();
        let mut content = self.content_blocks(element);
        if let [Block::Para(inlines)] = content.as_mut_slice()
            && matches!(inlines.as_slice(), [Inline::Image(..)])
        {
            content = vec![Block::Plain(std::mem::take(inlines))];
        }
        Block::Figure(
            identifier_attr(element),
            Caption {
                short: None,
                long: caption,
            },
            content,
        )
    }

    fn image(&mut self, element: &Element) -> Inline {
        let object = element.child("imageobject");
        let data = object.and_then(|object| object.descendant("imagedata"));
        let title = object
            .and_then(|object| object.child("objectinfo").or_else(|| object.child("info")))
            .and_then(|info| info.child("title"))
            .map(Element::text)
            .unwrap_or_default();
        let mut attr = Attr::empty();
        let mut url = String::new();
        if let Some(data) = data {
            attr.identifier = data.value("id").to_owned();
            attr.classes = data
                .value("role")
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            for (source, name) in [("width", "width"), ("depth", "height")] {
                if let Some(value) = data.attribute(source) {
                    attr.key_values.push((name.into(), value.into()));
                }
            }
            url = data.value("fileref").to_owned();
        }
        let description = element.child("alt").or_else(|| {
            let text = element.child("textobject")?;
            text.child("phrase").or(Some(text))
        });
        let alternate = match description {
            Some(text) if text.name == "textobject" => {
                let blocks = self.content_blocks(text);
                crate::xml_doc::blocks_to_inlines(&blocks)
            }
            Some(text) => trimmed(self.content_inlines(text)),
            None => Vec::new(),
        };
        Inline::Image(attr, alternate, Target { url, title })
    }

    fn lines(&mut self, element: &Element) -> Vec<Vec<Inline>> {
        let mut lines: Vec<Vec<Inline>> = Vec::new();
        for child in &element.children {
            match child {
                Content::Text(text) => {
                    for (index, piece) in text.split('\n').enumerate() {
                        if index > 0 || lines.is_empty() {
                            lines.push(Vec::new());
                        }
                        if let Some(line) = lines.last_mut() {
                            line.push(Inline::Str(piece.replace(' ', "\u{a0}")));
                        }
                    }
                }
                Content::Element(_) => {
                    let inlines = self.inline(child);
                    if lines.is_empty() {
                        lines.push(Vec::new());
                    }
                    if let Some(line) = lines.last_mut() {
                        line.extend(inlines);
                    }
                }
            }
        }
        lines
    }

    fn table(&mut self, element: &Element) -> Vec<Block> {
        let caption = title_element(element)
            .or_else(|| element.child("caption"))
            .map(|title| vec![Block::Plain(trimmed(self.content_inlines(title)))])
            .unwrap_or_default();
        let group = element.child("tgroup").unwrap_or(element);
        let column_elements: Vec<&Element> = if group.name == "tgroup" {
            group.named("colspec").collect()
        } else {
            let grouped = group.child("colgroup").unwrap_or(group);
            grouped.named("col").collect()
        };
        let names: Vec<&str> = column_elements
            .iter()
            .map(|column| column.value("colname"))
            .collect();
        let head_rows: Vec<Row> = group
            .child("thead")
            .map(|head| self.rows(head, &names))
            .unwrap_or_default();
        let body = group.child("tbody").unwrap_or(group);
        let body_rows = self.rows(body, &names);
        let columns = if column_elements.is_empty() {
            head_rows
                .iter()
                .chain(&body_rows)
                .map(|row| row.cells.len())
                .max()
                .unwrap_or(0)
        } else {
            column_elements.len()
        };
        if columns.saturating_mul(head_rows.len() + body_rows.len()) > MAX_TABLE_CELLS {
            self.error = Some(format!("table grid exceeds {MAX_TABLE_CELLS} cells"));
            return Vec::new();
        }
        let widths: Option<Vec<f64>> = column_elements
            .iter()
            .map(|column| leading_number(column.attribute("colwidth")?))
            .collect();
        let total: f64 = widths.iter().flatten().sum();
        let specs = (0..columns)
            .map(|index| ColumnSpec {
                alignment: column_elements
                    .get(index)
                    .map_or(Alignment::Default, |column| alignment(column)),
                width: widths
                    .as_ref()
                    .and_then(|widths| widths.get(index))
                    .filter(|_| total > 0.0)
                    .map(|width| width / total),
            })
            .collect();
        vec![Block::Table(Box::new(Table {
            attr: identifier_attr(element),
            caption: Caption {
                short: None,
                long: caption,
            },
            columns: specs,
            head: TableHead {
                attr: Attr::empty(),
                rows: crate::xml_tree::fitted_rows(head_rows, columns),
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: crate::xml_tree::fitted_rows(body_rows, columns),
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        }))]
    }

    fn rows(&mut self, element: &Element, names: &[&str]) -> Vec<Row> {
        element
            .elements()
            .filter(|row| matches!(row.name.as_str(), "row" | "tr"))
            .map(|row| Row {
                attr: Attr::empty(),
                cells: row
                    .elements()
                    .filter(|cell| matches!(cell.name.as_str(), "entry" | "td" | "th"))
                    .map(|cell| self.cell(cell, names))
                    .collect(),
            })
            .collect()
    }

    fn cell(&mut self, element: &Element, names: &[&str]) -> Cell {
        let position = |name: &str| {
            let name = element.attribute(name)?;
            names.iter().position(|column| *column == name)
        };
        let column_span = match (position("namest"), position("nameend")) {
            (Some(first), Some(last)) if last >= first => last - first + 1,
            _ => 1,
        };
        let more_rows: i64 = element.value("morerows").trim().parse().unwrap_or(0);
        Cell {
            attr: Attr::empty(),
            alignment: alignment(element),
            row_span: more_rows.max(0).saturating_add(1),
            column_span: i64::try_from(column_span).unwrap_or(1),
            blocks: self.mixed(element, Block::Plain),
        }
    }

    fn equations(&mut self, element: &Element, kind: MathType) -> Vec<Inline> {
        let mut inlines = Vec::new();
        for child in element.elements() {
            if child.name == "math" && child.namespace == MATHML && !child.prefix.is_empty() {
                inlines.extend(child.tex().map(|tex| Inline::Math(kind, tex)));
            } else if child.name == "mathphrase" {
                inlines.push(Inline::Math(kind, child.inner_markup()));
            }
        }
        inlines
    }

    fn content_inlines(&mut self, element: &Element) -> Vec<Inline> {
        let mut inlines = Inlines::default();
        for child in &element.children {
            let content = self.inline(child);
            inlines.extend(content);
        }
        inlines.0
    }

    fn inline(&mut self, content: &Content) -> Vec<Inline> {
        let element = match content {
            Content::Text(text) => return words(text),
            Content::Element(element) => element,
        };
        let mut inlines = self.element_inlines(element);
        let kept: Vec<_> = kept_attributes(element)
            .into_iter()
            .filter(|_| element.name != "emphasis")
            .collect();
        if !kept.is_empty() {
            for inline in &mut inlines {
                match inline {
                    Inline::Code(attr, _)
                    | Inline::Link(attr, _, _)
                    | Inline::Image(attr, _, _)
                    | Inline::Span(attr, _) => attr.key_values.extend_from_slice(&kept),
                    other => {
                        let inner = std::mem::replace(other, Inline::Space);
                        *other = Inline::Span(wrapper(&kept), vec![inner]);
                    }
                }
            }
        }
        inlines
    }

    fn element_inlines(&mut self, element: &Element) -> Vec<Inline> {
        let class_span = |class: &str, content: Vec<Inline>| {
            let attr = Attr {
                classes: vec![class.to_owned()],
                ..Attr::empty()
            };
            vec![Inline::Span(attr, content)]
        };
        match element.name.as_str() {
            "anchor" => vec![Inline::Span(identifier_attr(element), Vec::new())],
            "phrase" => {
                let content = self.content_inlines(element);
                let classes: Vec<String> = element
                    .value("role")
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
                if classes.is_empty() && element.value("id").is_empty() {
                    content
                } else {
                    let attr = Attr {
                        classes,
                        ..identifier_attr(element)
                    };
                    vec![Inline::Span(attr, content)]
                }
            }
            "indexterm" => {
                let mut attr = Attr {
                    classes: vec!["indexterm".into()],
                    ..identifier_attr(element)
                };
                for name in ["see", "seealso"] {
                    if let Some(value) = element.child(name) {
                        attr.key_values.push((name.into(), value.text()));
                    }
                }
                vec![Inline::Span(attr, Vec::new())]
            }
            "equation" | "informalequation" => self.equations(element, MathType::DisplayMath),
            "inlineequation" => self.equations(element, MathType::InlineMath),
            "subscript" => vec![Inline::Subscript(self.content_inlines(element))],
            "superscript" => vec![Inline::Superscript(self.content_inlines(element))],
            "inlinemediaobject" | "mediaobject" => vec![self.image(element)],
            "quote" => {
                let kind = self.quote;
                self.quote = match kind {
                    QuoteType::DoubleQuote => QuoteType::SingleQuote,
                    QuoteType::SingleQuote => QuoteType::DoubleQuote,
                };
                let content = self.content_inlines(element);
                self.quote = kind;
                vec![Inline::Quoted(kind, content)]
            }
            "simplelist" => {
                let mut inlines = Inlines::default();
                for (index, member) in element.named("member").enumerate() {
                    if index > 0 {
                        inlines.extend(words(", "));
                    }
                    inlines.extend(trimmed(self.content_inlines(member)));
                }
                inlines.0
            }
            "segmentedlist" => self.segmented_list(element),
            "classname" | "code" | "command" | "computeroutput" | "constant" | "envar"
            | "filename" | "function" | "literal" | "markup" | "option" | "parameter"
            | "prompt" | "symbol" | "systemitem" | "type" | "userinput" | "varname"
            | "cmdsynopsis" => {
                let mut attr = Attr::empty();
                if let Some(language) = element.attribute("language") {
                    attr.classes.push(language.to_owned());
                }
                let text = element.text();
                let words: Vec<&str> = text.split_whitespace().collect();
                vec![Inline::Code(attr, words.join(" "))]
            }
            "keycombo" => class_span("keycombo", self.joined(element, &words("+"))),
            "menuchoice" => class_span("menuchoice", self.joined(element, &words(" > "))),
            "xref" => vec![self.cross_reference(element)],
            "email" => {
                let address = element.text();
                vec![link(
                    Attr::empty(),
                    words(&address),
                    format!("mailto:{address}"),
                )]
            }
            "uri" => {
                let address = element.text();
                vec![link(Attr::empty(), words(&address), address)]
            }
            "ulink" => {
                let content = self.content_inlines(element);
                vec![link(
                    Attr::empty(),
                    content,
                    element.value("url").to_owned(),
                )]
            }
            "link" => {
                let mut content = self.content_inlines(element);
                let url = match element.attribute("href") {
                    Some(url) => url.to_owned(),
                    None => format!("#{}", element.value("linkend")),
                };
                if content.is_empty() {
                    content = words(&url);
                }
                let attr = Attr {
                    classes: element
                        .value("role")
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect(),
                    ..Attr::empty()
                };
                vec![link(attr, content, url)]
            }
            "foreignphrase" | "wordasword" => {
                vec![Inline::Emph(self.content_inlines(element))]
            }
            "emphasis" => {
                let content = self.content_inlines(element);
                vec![match element.value("role") {
                    "bold" | "strong" => Inline::Strong(content),
                    "strikethrough" => Inline::Strikeout(content),
                    "underline" => Inline::Underline(content),
                    _ => Inline::Emph(content),
                }]
            }
            "footnote" => vec![Inline::Note(self.content_blocks(element))],
            "title" | "titleabbrev" | "footnoteref" | "co" | "coref" | "graphic" | "info" => {
                Vec::new()
            }
            "replaceable" => self.bracketed(element, "<", ">"),
            "optional" => self.bracketed(element, "[", "]"),
            _ => self.content_inlines(element),
        }
    }

    fn bracketed(&mut self, element: &Element, open: &str, close: &str) -> Vec<Inline> {
        let mut inlines = Inlines::from(vec![Inline::Str(open.into())]);
        inlines.extend(self.content_inlines(element));
        inlines.push(Inline::Str(close.into()));
        inlines.0
    }

    /// The child elements with a separator between them.
    fn joined(&mut self, element: &Element, separator: &[Inline]) -> Vec<Inline> {
        let mut inlines = Inlines::default();
        for (index, child) in element.children.iter().enumerate() {
            if let Content::Text(text) = child
                && text.trim().is_empty()
            {
                continue;
            }
            if index > 0 && !inlines.0.is_empty() {
                inlines.extend(separator.to_vec());
            }
            let content = self.inline(child);
            inlines.extend(content);
        }
        inlines.0
    }

    fn segmented_list(&mut self, element: &Element) -> Vec<Inline> {
        let mut inlines = Inlines::from(vec![Inline::LineBreak]);
        if let Some(title) = element.child("title") {
            inlines.push(Inline::Strong(self.content_inlines(title)));
            inlines.push(Inline::LineBreak);
        }
        let titles: Vec<Vec<Inline>> = element
            .named("segtitle")
            .map(|title| self.content_inlines(title))
            .collect();
        for item in element.named("seglistitem") {
            for (index, segment) in item.named("seg").enumerate() {
                if let Some(title) = titles.get(index) {
                    inlines.push(Inline::Strong(title.clone()));
                    inlines.extend(words(": "));
                }
                inlines.extend(self.content_inlines(segment));
                inlines.push(Inline::LineBreak);
            }
        }
        inlines.0
    }

    fn cross_reference(&mut self, element: &Element) -> Inline {
        let target = element.value("linkend");
        let end_term = element
            .attribute("endterm")
            .and_then(|term| self.identified.get(term))
            .map(|term| term.own_text());
        let label = end_term.unwrap_or_else(|| {
            self.identified
                .get(target)
                .map_or_else(|| "???".into(), |element| reference_label(element))
        });
        link(Attr::empty(), words(&label), format!("#{target}"))
    }

    fn metadata_field(&mut self, element: &Element) {
        let value = match element.name.as_str() {
            "title" | "subtitle" | "date" | "releaseinfo" | "address" => {
                MetaValue::Inlines(trimmed(self.content_inlines(element)))
            }
            "copyright" => MetaValue::Inlines(trimmed(self.content_inlines(element))),
            "author" => MetaValue::Inlines(self.author(element)),
            "authorgroup" => MetaValue::List(
                element
                    .named("author")
                    .map(|author| MetaValue::Inlines(self.author(author)))
                    .collect(),
            ),
            "abstract" => MetaValue::Blocks(self.content_blocks(element)),
            name if is_metadata(name) => {
                for child in element.elements() {
                    self.metadata_field(child);
                }
                return;
            }
            _ => return,
        };
        let field = match element.name.as_str() {
            "authorgroup" => "author",
            name => name,
        };
        self.metadata.insert(field.to_owned(), value);
    }

    /// Names and other parts of an author, separated by spaces.
    fn author(&mut self, element: &Element) -> Vec<Inline> {
        let mut inlines = Inlines::default();
        for (index, element) in element.elements().enumerate() {
            if index > 0 {
                inlines.push(Inline::Space);
            }
            inlines.extend(trimmed(self.content_inlines(element)));
        }
        inlines.0
    }
}

/// Text that stands for an element in references to it.
fn reference_label(element: &Element) -> String {
    if let Some(label) = element.attribute("xreflabel") {
        return label.to_owned();
    }
    let own_text = |name: &str| {
        element
            .descendant(name)
            .map_or_else(|| "???".into(), Element::own_text)
    };
    match element.name.as_str() {
        "book" | "part" | "chapter" | "section" | "sect1" | "sect2" | "sect3" | "sect4"
        | "sect5" | "figure" | "table" => {
            title_element(element).map_or_else(|| "???".into(), Element::own_text)
        }
        "cmdsynopsis" => own_text("command"),
        "funcsynopsis" => own_text("function"),
        name => format!("{name}_title"),
    }
}

fn link(attr: Attr, content: Vec<Inline>, url: String) -> Inline {
    Inline::Link(
        attr,
        content,
        Target {
            url,
            title: String::new(),
        },
    )
}

fn code_block(element: &Element) -> Block {
    let mut attr = identifier_attr(element);
    if let Some(language) = element.attribute("language") {
        attr.classes.push(language.to_owned());
    }
    if element.value("linenumbering") == "numbered" {
        attr.classes.push("numberLines".into());
    }
    Block::CodeBlock(attr, element.text().trim_matches('\n').to_owned())
}

fn alignment(element: &Element) -> Alignment {
    match element.value("align") {
        "left" => Alignment::Left,
        "right" => Alignment::Right,
        "center" => Alignment::Center,
        _ => Alignment::Default,
    }
}

/// The number at the start of a column width such as `2*` or `1.5in`.
fn leading_number(width: &str) -> Option<f64> {
    let width = width.trim_start();
    let end = width
        .find(|character: char| !character.is_ascii_digit() && character != '.')
        .unwrap_or(width.len());
    width[..end].parse().ok()
}
