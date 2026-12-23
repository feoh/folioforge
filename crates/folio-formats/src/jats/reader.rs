//! JATS article and BITS book input.

use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tab_options::normalize_source;
use crate::xml_tree::{
    Content, CopyBudget, Element, Inlines, MATHML, MAX_XML_BYTES, XLINK, fitted_rows, parse,
    trimmed, words,
};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColumnSpec, Document, Inline,
    ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType, MetaValue, QuoteType, Row,
    Table, TableBody, TableFoot, TableHead, Target,
};
use folio_core::resource::ConversionContext;
use std::collections::{BTreeMap, HashMap};

/// Most cells a table may have after its rows are filled up.
const MAX_TABLE_CELLS: usize = 4_000_000;
/// Section level at which the title of a caption stands.
const CAPTION_LEVEL: i64 = 6;

pub struct JatsReader;

impl Reader for JatsReader {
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
            "jats",
            MAX_XML_BYTES,
        )
        .map_err(error)?;
        let limits = context.validation_limits();
        let root = Element {
            children: parse(&source, limits).map_err(error)?,
            ..Element::default()
        };
        let mut reader = Jats {
            footnotes: HashMap::new(),
            copies: CopyBudget::new(limits.max_nodes),
            metadata: BTreeMap::new(),
            is_book: false,
            in_figure: false,
            level: 0,
            error: None,
        };
        // References inside the notes themselves stay links.
        let mut footnotes = HashMap::new();
        reader.collect_footnotes(&root, &mut footnotes);
        reader.footnotes = footnotes;
        let blocks = reader.content_blocks(&root);
        if let Some(message) = reader.error {
            return Err(error(message));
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
    FormatError::new("jats", message)
}

struct Footnote {
    blocks: Vec<Block>,
    nodes: usize,
    bytes: usize,
}

struct Jats<'a> {
    footnotes: HashMap<&'a str, Footnote>,
    copies: CopyBudget,
    metadata: BTreeMap<String, MetaValue>,
    is_book: bool,
    /// Captions are dropped in a figure, up to the end of a nested one.
    in_figure: bool,
    /// Level of the enclosing section.
    level: i64,
    error: Option<String>,
}

fn identifier_attr(element: &Element) -> Attr {
    Attr {
        identifier: element.value("id").to_owned(),
        ..Attr::empty()
    }
}

/// Identifier and language of code.
fn code_attr(element: &Element) -> Attr {
    Attr {
        classes: element
            .attribute("language")
            .map(str::to_owned)
            .into_iter()
            .collect(),
        ..identifier_attr(element)
    }
}

/// Every element below `element` that is wanted, without looking inside those
/// that were found.
fn descendants<'a>(
    element: &'a Element,
    is_wanted: fn(&Element) -> bool,
    found: &mut Vec<&'a Element>,
) {
    for child in element.elements() {
        if is_wanted(child) {
            found.push(child);
        } else {
            descendants(child, is_wanted, found);
        }
    }
}

fn is_metadata(name: &str) -> bool {
    matches!(
        name,
        "article-meta" | "book-meta" | "journal-meta" | "custom-meta"
    )
}

/// Elements whose title is a heading and whose sections are one level deeper.
fn is_section(name: &str) -> bool {
    matches!(
        name,
        "abstract"
            | "ack"
            | "answer"
            | "answer-set"
            | "app"
            | "app-group"
            | "author-comment"
            | "author-notes"
            | "back"
            | "bio"
            | "explanation"
            | "glossary"
            | "index"
            | "index-div"
            | "kwd-group"
            | "legend"
            | "list-item"
            | "notes"
            | "option"
            | "question"
            | "question-preamble"
            | "question-wrap-group"
            | "sec"
            | "statement"
            | "supplement"
            | "table-wrap-foot"
            | "toc"
            | "toc-div"
            | "toc-entry"
            | "trans-abstract"
            | "verse-group"
    )
}

/// Elements that interrupt a paragraph they appear in.
fn is_block(element: &Element) -> bool {
    match element.name.as_str() {
        "ack"
        | "address"
        | "answer"
        | "answer-set"
        | "array"
        | "boxed-text"
        | "chem-struct-wrap"
        | "code"
        | "def-list"
        | "disp-formula-group"
        | "disp-quote"
        | "explanation"
        | "fig"
        | "fig-group"
        | "graphic"
        | "list"
        | "media"
        | "p"
        | "preformat"
        | "question"
        | "question-wrap"
        | "question-wrap-group"
        | "related-article"
        | "speech"
        | "statement"
        | "supplementary-material"
        | "table-wrap"
        | "table-wrap-group"
        | "verse-group" => true,
        "alternatives" => formula(element).is_none(),
        "disp-formula" => {
            let mut children = element.elements();
            match (children.next(), children.next()) {
                (Some(only), None) => {
                    formula(element).is_none()
                        && (only.name != "alternatives" || formula(only).is_none())
                }
                _ => true,
            }
        }
        _ => false,
    }
}

/// TeX for the formula directly inside an element. TeX source is preferred to
/// MathML.
fn formula(element: &Element) -> Option<String> {
    match element.child("tex-math") {
        Some(tex) => Some(tex.own_text()),
        None => element
            .elements()
            .find(|child| is_mathml(child))
            .map(|math| math.tex().unwrap_or_default()),
    }
}

fn is_mathml(element: &Element) -> bool {
    element.name == "math" && *element.namespace == *MATHML
}

fn title_element(element: &Element) -> Option<&Element> {
    element.child("title").or_else(|| {
        ["index-title-group", "toc-title-group"]
            .iter()
            .find_map(|group| element.child(group))
            .and_then(|group| group.child("title"))
    })
}

fn paragraph(inline: Inline) -> Vec<Block> {
    vec![Block::Para(vec![inline])]
}

impl<'a> Jats<'a> {
    /// Read the notes of footnote groups. The last note with an identifier
    /// counts.
    fn collect_footnotes(
        &mut self,
        element: &'a Element,
        footnotes: &mut HashMap<&'a str, Footnote>,
    ) {
        for child in element.elements() {
            if child.name == "fn-group" {
                for note in child.named("fn") {
                    if let Some(identifier) = note.attribute("id") {
                        let footnote = Footnote {
                            blocks: self.content_blocks(note),
                            nodes: note.node_count(),
                            bytes: note.text().len(),
                        };
                        footnotes.insert(identifier, footnote);
                    }
                }
            } else if !is_metadata(&child.name) {
                self.collect_footnotes(child, footnotes);
            }
        }
    }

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
        match element.name.as_str() {
            "p" => self.mixed(element, Block::Para),
            "code" | "preformat" => vec![Block::CodeBlock(
                code_attr(element),
                element.text().trim_matches('\n').to_owned(),
            )],
            "list" => self.section(element, None, |reader, list| {
                let items = list
                    .named("list-item")
                    .map(|item| reader.section(item, None, Self::content_blocks))
                    .collect();
                vec![match list.value("list-type") {
                    "bullet" => Block::BulletList(items),
                    kind => {
                        let mut attributes = list_attributes(kind);
                        let first = list.named("list-item").next();
                        if let Some(number) = first
                            .and_then(|item| item.child("label"))
                            .and_then(|label| label_number(&label.own_text()))
                        {
                            attributes.start = number;
                        }
                        Block::OrderedList(attributes, items)
                    }
                }]
            }),
            "def-list" => self.section(element, None, |reader, list| {
                let entries = list
                    .named("def-item")
                    .map(|item| reader.definition(item))
                    .collect();
                vec![Block::DefinitionList(entries)]
            }),
            "disp-quote" => self.section(element, None, Self::quotation),
            "foreword" => self.section(element, Some("Foreword"), Self::content_blocks),
            "preface" => self.section(element, Some("Preface"), Self::content_blocks),
            "dedication" => self.section(element, Some("Dedication"), Self::content_blocks),
            "caption" if self.in_figure => Vec::new(),
            "caption" => {
                let content =
                    self.section_at(element, CAPTION_LEVEL, None, &mut Self::content_blocks);
                vec![Block::Div(class_attr(element), content)]
            }
            "table-wrap" | "fig-group" => {
                let content = self.content_blocks(element);
                vec![Block::Div(class_attr(element), content)]
            }
            "disp-formula" => match formula(element) {
                Some(tex) => paragraph(Inline::Math(MathType::DisplayMath, tex)),
                None => {
                    let content = self.content_blocks(element);
                    vec![Block::Div(class_attr(element), content)]
                }
            },
            "alternatives" => match formula(element) {
                Some(tex) => paragraph(Inline::Math(MathType::DisplayMath, tex)),
                None => self.content_blocks(element),
            },
            "graphic" => paragraph(self.image(element)),
            "fig" => vec![self.figure(element)],
            "table" => self.table(element),
            "ref-list" => self.reference_list(element),
            "article-meta" => {
                self.article_metadata(element);
                Vec::new()
            }
            "book-meta" => {
                self.book_metadata(element);
                Vec::new()
            }
            "journal-meta" | "custom-meta" | "fn-group" | "title" | "label" => Vec::new(),
            "book" | "book-part-wrapper" => {
                self.is_book = true;
                self.content_blocks(element)
            }
            name if is_section(name) => self.section(element, None, Self::content_blocks),
            _ => self.content_blocks(element),
        }
    }

    /// Content in which runs of inlines become paragraphs between blocks.
    fn mixed(&mut self, element: &Element, wrap: fn(Vec<Inline>) -> Block) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut run = Inlines::default();
        for child in &element.children {
            match child {
                Content::Element(element) if is_block(element) => {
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

    fn section(
        &mut self,
        element: &Element,
        default_title: Option<&str>,
        mut content: impl FnMut(&mut Self, &Element) -> Vec<Block>,
    ) -> Vec<Block> {
        self.section_at(element, self.level + 1, default_title, &mut content)
    }

    fn section_at(
        &mut self,
        element: &Element,
        level: i64,
        default_title: Option<&str>,
        content: &mut dyn FnMut(&mut Self, &Element) -> Vec<Block>,
    ) -> Vec<Block> {
        let title = match title_element(element) {
            Some(title) => trimmed(self.content_inlines(title)),
            None => default_title.map(words).unwrap_or_default(),
        };
        let mut blocks = Vec::new();
        if !title.is_empty() {
            let shown = level + i64::from(self.is_book);
            blocks.push(Block::Header(shown, identifier_attr(element), title));
        }
        let outer = std::mem::replace(&mut self.level, level);
        blocks.extend(content(self, element));
        self.level = outer;
        blocks
    }

    fn quotation(&mut self, element: &Element) -> Vec<Block> {
        let mut blocks = self.content_blocks(element);
        if let Some(attribution) = element.child("attrib") {
            // The attribution is also part of the content.
            let bytes = attribution.text().len();
            if let Err(message) = self.copies.charge(attribution.node_count(), bytes) {
                self.error = Some(format!("attribution {message}"));
                return Vec::new();
            }
            let mut inlines = Inlines::from(vec![Inline::Str("— ".into())]);
            inlines.extend(self.content_inlines(attribution));
            blocks.push(Block::Para(inlines.0));
        }
        vec![Block::BlockQuote(blocks)]
    }

    fn definition(&mut self, item: &Element) -> (Vec<Inline>, Vec<Vec<Block>>) {
        let mut term = Inlines::default();
        for (index, element) in item.named("term").enumerate() {
            if index > 0 {
                term.push(Inline::Str("; ".into()));
            }
            term.extend(trimmed(self.content_inlines(element)));
        }
        let definitions = item
            .named("def")
            .map(|definition| self.content_blocks(definition))
            .collect();
        (term.0, definitions)
    }

    fn figure(&mut self, element: &Element) -> Block {
        let mut caption = Inlines::default();
        if let Some(element) = element.child("caption") {
            for (index, part) in element.elements().enumerate() {
                if index > 0 {
                    caption.push(Inline::LineBreak);
                }
                caption.extend(trimmed(self.content_inlines(part)));
            }
        }
        self.in_figure = true;
        let content = self.content_blocks(element);
        self.in_figure = false;
        Block::Figure(identifier_attr(element), plain_caption(caption.0), content)
    }

    fn image(&mut self, element: &Element) -> Inline {
        let description = element
            .descendant("alt-text")
            .map(|text| self.content_inlines(text))
            .unwrap_or_default();
        Inline::Image(
            identifier_attr(element),
            description,
            Target {
                url: element.value("href").to_owned(),
                title: element.value("title").to_owned(),
            },
        )
    }

    fn table(&mut self, element: &Element) -> Vec<Block> {
        let caption = element
            .elements()
            .find(|child| matches!(child.name.as_str(), "title" | "caption"))
            .map(|title| trimmed(self.content_inlines(title)))
            .unwrap_or_default();
        let group = element.child("tgroup").unwrap_or(element);
        let column_elements: Vec<&Element> = if group.name == "tgroup" {
            group.named("colspec").collect()
        } else {
            let grouped = group.child("colgroup").unwrap_or(group);
            grouped.named("col").collect()
        };
        let head = group.child("thead").map(|head| self.rows(head));
        let foot = group.child("tfoot").map(|foot| self.rows(foot));
        let bodies: Vec<Vec<Row>> = group.named("tbody").map(|body| self.rows(body)).collect();
        // Rows after the first body do not add columns.
        let widest_row = bodies
            .first()
            .into_iter()
            .flatten()
            .map(|row| row.cells.len())
            .max()
            .unwrap_or(0);
        let widths: Option<Vec<f64>> = column_elements
            .iter()
            .map(|column| leading_number(column.attribute("colwidth")?))
            .collect();
        let columns = match &widths {
            Some(widths) if !widths.is_empty() => widths.len(),
            _ if column_elements.is_empty() => widest_row,
            _ => widest_row.min(column_elements.len()),
        };
        let row_count: usize = bodies.iter().chain(&head).chain(&foot).map(Vec::len).sum();
        if columns.saturating_mul(row_count) > MAX_TABLE_CELLS {
            self.error = Some(format!("table grid exceeds {MAX_TABLE_CELLS} cells"));
            return Vec::new();
        }
        if !crate::table_fill::may_fill(row_count, columns) {
            return Vec::new();
        }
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
        let fitted = |rows: Option<Vec<Row>>| fitted_rows(rows.unwrap_or_default(), columns);
        vec![Block::Table(Box::new(Table {
            attr: Attr::empty(),
            caption: plain_caption(caption),
            columns: specs,
            head: TableHead {
                attr: Attr::empty(),
                rows: fitted(head),
            },
            bodies: bodies
                .into_iter()
                .map(|rows| TableBody {
                    attr: Attr::empty(),
                    row_head_columns: 0,
                    intermediate_head: Vec::new(),
                    body_rows: fitted(Some(rows)),
                })
                .collect(),
            foot: TableFoot {
                attr: Attr::empty(),
                rows: fitted(foot),
            },
        }))]
    }

    fn rows(&mut self, element: &Element) -> Vec<Row> {
        element
            .elements()
            .filter(|row| matches!(row.name.as_str(), "row" | "tr"))
            .map(|row| Row {
                attr: Attr::empty(),
                cells: row
                    .elements()
                    .filter(|cell| matches!(cell.name.as_str(), "entry" | "td" | "th"))
                    .map(|cell| self.cell(cell))
                    .collect(),
            })
            .collect()
    }

    fn cell(&mut self, element: &Element) -> Cell {
        let span = |name: &str| {
            let span: i64 = element.value(name).trim().parse().unwrap_or(1);
            span.max(1)
        };
        Cell {
            attr: Attr::empty(),
            alignment: alignment(element),
            row_span: span("rowspan"),
            column_span: span("colspan"),
            blocks: self.mixed(element, Block::Plain),
        }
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
        let inline = match element.name.as_str() {
            "italic" => Inline::Emph(self.content_inlines(element)),
            "bold" => Inline::Strong(self.content_inlines(element)),
            "strike" => Inline::Strikeout(self.content_inlines(element)),
            "sub" => Inline::Subscript(self.content_inlines(element)),
            "sup" => Inline::Superscript(self.content_inlines(element)),
            "underline" => Inline::Underline(self.content_inlines(element)),
            "sc" => Inline::SmallCaps(self.content_inlines(element)),
            "break" => Inline::LineBreak,
            "code" | "monospace" => Inline::Code(code_attr(element), element.text()),
            "disp-quote" => Inline::Quoted(QuoteType::DoubleQuote, self.content_inlines(element)),
            "inline-graphic" => self.image(element),
            "fn" => Inline::Note(self.content_blocks(element)),
            "tex-math" => Inline::Math(MathType::InlineMath, element.own_text()),
            "math" if is_mathml(element) => {
                Inline::Math(MathType::InlineMath, element.tex().unwrap_or_default())
            }
            "inline-formula" => return formula_inline(element, MathType::InlineMath),
            "alternatives" => {
                let formula = math(element, MathType::InlineMath);
                return if formula.is_empty() {
                    self.content_inlines(element)
                } else {
                    formula
                };
            }
            "disp-formula" => return formula_inline(element, MathType::DisplayMath),
            "email" => {
                let address = element.own_text();
                link(
                    Attr::empty(),
                    vec![Inline::Str(address.clone())],
                    format!("mailto:{address}"),
                )
            }
            "uri" => {
                let address = element.own_text();
                link(
                    Attr::empty(),
                    vec![Inline::Str(address.clone())],
                    address.clone(),
                )
            }
            "ext-link" => {
                let mut content = self.content_inlines(element);
                let url = match element.attribute_in(XLINK, "href") {
                    Some(url) => url.to_owned(),
                    None => format!("#{}", element.value("rid")),
                };
                if content.is_empty() {
                    content = vec![Inline::Str(url.clone())];
                }
                Inline::Link(
                    identifier_attr(element),
                    content,
                    Target {
                        url,
                        title: element
                            .attribute_in(XLINK, "title")
                            .unwrap_or_default()
                            .to_owned(),
                    },
                )
            }
            "xref" => return self.cross_reference(element),
            _ => return self.content_inlines(element),
        };
        vec![inline]
    }

    fn cross_reference(&mut self, element: &Element) -> Vec<Inline> {
        let target = element.value("rid");
        let kind = element.attribute("ref-type");
        if kind == Some("fn")
            && let Some(footnote) = self.footnotes.get(target)
        {
            if let Err(message) = self.copies.charge(footnote.nodes, footnote.bytes) {
                self.error = Some(format!("footnote expansion {message}"));
                return Vec::new();
            }
            return vec![Inline::Note(footnote.blocks.clone())];
        }
        let content = self.content_inlines(element);
        if kind == Some("bibr") {
            let citations = target
                .split_whitespace()
                .map(|identifier| Citation {
                    id: identifier.to_owned(),
                    prefix: Vec::new(),
                    suffix: Vec::new(),
                    mode: CitationMode::NormalCitation,
                    note_number: 0,
                    hash: 0,
                })
                .collect();
            return vec![Inline::Cite(citations, content)];
        }
        let mut attr = identifier_attr(element);
        if let Some(kind) = kind {
            attr.key_values.push(("ref-type".into(), kind.into()));
        }
        vec![link(attr, content, format!("#{target}"))]
    }

    fn reference_list(&mut self, element: &Element) -> Vec<Block> {
        let title = element
            .child("title")
            .map(|title| self.content_inlines(title));
        let references = element
            .named("ref")
            .map(|reference| MetaValue::Map(self.reference(reference)))
            .collect();
        self.metadata
            .insert("references".into(), MetaValue::List(references));
        let mut blocks = Vec::new();
        if let Some(title) = title {
            blocks.push(Block::Header(1, Attr::empty(), title));
        }
        let attr = Attr {
            identifier: "refs".into(),
            ..Attr::empty()
        };
        blocks.push(Block::Div(attr, Vec::new()));
        blocks
    }

    /// CSL fields of a reference. Pandoc reads only `element-citation`.
    fn reference(&mut self, reference: &Element) -> BTreeMap<String, MetaValue> {
        let mut fields = BTreeMap::new();
        let string = |text: &str| MetaValue::String(text.to_owned());
        fields.insert("id".to_owned(), string(reference.value("id")));
        let Some(citation) = reference.child("element-citation") else {
            return fields;
        };
        let kind = match citation.value("publication-type") {
            "journal" => "article-journal",
            kind => kind,
        };
        fields.insert("type".into(), string(kind));
        let source_field = if citation.child("article-title").is_some() {
            "container-title"
        } else {
            "title"
        };
        for element in citation.elements() {
            let field = match element.name.as_str() {
                "article-title" => "title",
                "source" => source_field,
                "publisher-name" => "publisher",
                "publisher-loc" => "publisher-place",
                "volume" => "volume",
                "issue" => "issue",
                "isbn" => "ISBN",
                "issn" => "ISSN",
                "uri" => "url",
                "edition" => {
                    fields.insert("edition".into(), string(&element.own_text()));
                    continue;
                }
                "pub-id" => {
                    let field = match element.value("pub-id-type") {
                        "doi" => "DOI",
                        "pmid" => "PMID",
                        _ => continue,
                    };
                    fields.insert(field.into(), string(&element.own_text()));
                    continue;
                }
                "person-group" => {
                    let names = element
                        .named("name")
                        .map(|name| {
                            let parts = [("family", "surname"), ("given", "given-names")];
                            MetaValue::Map(
                                parts
                                    .into_iter()
                                    .map(|(field, part)| {
                                        let value = self.child_inlines(name, part);
                                        (field.to_owned(), MetaValue::Inlines(value))
                                    })
                                    .collect(),
                            )
                        })
                        .collect();
                    fields.insert(
                        element.value("person-group-type").to_owned(),
                        MetaValue::List(names),
                    );
                    continue;
                }
                _ => continue,
            };
            let value = trimmed(self.content_inlines(element));
            fields.insert(field.into(), MetaValue::Inlines(value));
        }
        for (first, last, only, both) in [
            ("year", "month", "issued", "issued"),
            ("fpage", "lpage", "page-first", "page"),
        ] {
            if citation.child(first).is_none() {
                continue;
            }
            let mut value = Inlines::from(self.child_inlines(citation, first));
            let mut field = only;
            if citation.child(last).is_some() {
                field = both;
                value.push(Inline::Str("-".into()));
                value.extend(self.child_inlines(citation, last));
            }
            fields.insert(field.into(), MetaValue::Inlines(value.0));
        }
        fields
    }

    fn child_inlines(&mut self, element: &Element, name: &str) -> Vec<Inline> {
        element
            .child(name)
            .map(|child| trimmed(self.content_inlines(child)))
            .unwrap_or_default()
    }

    fn set_inlines(&mut self, field: &str, element: Option<&Element>) {
        if let Some(element) = element {
            let value = trimmed(self.content_inlines(element));
            if !value.is_empty() {
                self.metadata
                    .insert(field.to_owned(), MetaValue::Inlines(value));
            }
        }
    }

    fn set_subtitle(&mut self, element: Option<&Element>) {
        if let Some(element) = element {
            let mut value = Inlines::from(vec![Inline::Str(":".into()), Inline::Space]);
            value.extend(trimmed(self.content_inlines(element)));
            self.metadata
                .insert("subtitle".into(), MetaValue::Inlines(value.0));
        }
    }

    fn article_metadata(&mut self, element: &Element) {
        self.set_inlines("title", element.descendant("article-title"));
        self.set_subtitle(element.descendant("subtitle"));
        self.shared_metadata(element);
    }

    fn book_metadata(&mut self, element: &Element) {
        if let Some(group) = element.descendant("book-title-group") {
            self.set_inlines("title", group.descendant("book-title"));
            self.set_subtitle(group.descendant("subtitle"));
        }
        self.shared_metadata(element);
    }

    fn shared_metadata(&mut self, element: &Element) {
        self.authors(element);
        let institutions: Vec<MetaValue> = element
            .named("aff")
            .map(|affiliation| MetaValue::Inlines(trimmed(self.content_inlines(affiliation))))
            .collect();
        if !institutions.is_empty() {
            self.metadata
                .insert("institute".into(), MetaValue::List(institutions));
        }
        if let Some(date) = element.descendant("pub-date") {
            self.metadata.insert(
                "date".into(),
                MetaValue::Inlines(trimmed(words(&publication_date(date)))),
            );
        }
        if let Some(element) = element.descendant("abstract") {
            let level = std::mem::replace(&mut self.level, 0);
            let blocks = self.content_blocks(element);
            self.level = level;
            self.metadata
                .insert("abstract".into(), MetaValue::Blocks(blocks));
        }
        let copyright: BTreeMap<String, MetaValue> = ["statement", "year", "holder"]
            .into_iter()
            .filter_map(|part| {
                let element = element.descendant(&format!("copyright-{part}"))?;
                Some((part.to_owned(), MetaValue::String(element.own_text())))
            })
            .collect();
        if !copyright.is_empty() {
            self.metadata
                .insert("copyright".into(), MetaValue::Map(copyright));
        }
        if let Some(element) = element.descendant("license") {
            let mut license = BTreeMap::new();
            if let Some(kind) = element.attribute("license-type") {
                license.insert("type".to_owned(), MetaValue::String(kind.to_owned()));
            }
            if let Some(text) = element.descendant("license-p") {
                license.insert("text".to_owned(), MetaValue::String(text.own_text()));
            }
            if !license.is_empty() {
                self.metadata
                    .insert("license".into(), MetaValue::Map(license));
            }
        }
    }

    fn authors(&mut self, element: &Element) {
        let mut contributors = Vec::new();
        descendants(
            element,
            |child| child.name == "contrib" && child.value("contrib-type") == "author",
            &mut contributors,
        );
        let mut authors: Vec<Inlines> = contributors
            .into_iter()
            .map(|contributor| {
                let mut name = Inlines::default();
                for part in ["given-names", "surname"] {
                    let part = contributor
                        .descendant(part)
                        .map(|part| trimmed(self.content_inlines(part)))
                        .unwrap_or_default();
                    if !name.0.is_empty() && !part.is_empty() {
                        name.push(Inline::Space);
                    }
                    name.extend(part);
                }
                name
            })
            .collect();
        let Some(last) = authors.last_mut() else {
            return;
        };
        let mut notes = Vec::new();
        descendants(element, |child| child.name == "author-notes", &mut notes);
        for note in notes {
            last.extend(trimmed(self.content_inlines(note)));
        }
        let authors = authors
            .into_iter()
            .map(|author| MetaValue::Inlines(author.0))
            .collect();
        self.metadata
            .insert("author".into(), MetaValue::List(authors));
    }
}

fn class_attr(element: &Element) -> Attr {
    Attr {
        classes: vec![element.name.clone()],
        ..identifier_attr(element)
    }
}

/// The number that a label such as `3` or `(3)` gives.
fn label_number(label: &str) -> Option<i64> {
    let mut number = label.trim();
    while let Some(inner) = number
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
    {
        number = inner.trim();
    }
    let digits = number.strip_prefix('-').unwrap_or(number);
    (!digits.starts_with('+')).then(|| number.parse().ok())?
}

fn list_attributes(kind: &str) -> ListAttributes {
    ListAttributes {
        start: 1,
        style: match kind {
            "alpha-lower" => ListNumberStyle::LowerAlpha,
            "alpha-upper" => ListNumberStyle::UpperAlpha,
            "roman-lower" => ListNumberStyle::LowerRoman,
            "roman-upper" => ListNumberStyle::UpperRoman,
            _ => ListNumberStyle::DefaultStyle,
        },
        delimiter: ListNumberDelimiter::DefaultDelim,
    }
}

fn plain_caption(inlines: Vec<Inline>) -> Caption {
    Caption {
        short: None,
        long: if inlines.is_empty() {
            Vec::new()
        } else {
            vec![Block::Plain(inlines)]
        },
    }
}

fn math(element: &Element, kind: MathType) -> Vec<Inline> {
    formula(element)
        .map(|tex| Inline::Math(kind, tex))
        .into_iter()
        .collect()
}

/// The formula in an element or in the alternatives that it offers.
fn formula_inline(element: &Element, kind: MathType) -> Vec<Inline> {
    let inlines = math(element, kind);
    match element.child("alternatives") {
        Some(alternatives) if inlines.is_empty() => math(alternatives, kind),
        _ => inlines,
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

/// Date of publication as `YYYY`, `YYYY-MM` or `YYYY-MM-DD`.
fn publication_date(date: &Element) -> String {
    if let Some(iso) = date.attribute("iso-8601-date") {
        return iso.to_owned();
    }
    let part =
        |name: &str| -> Option<u64> { date.descendant(name)?.own_text().trim().parse().ok() };
    match (part("year"), part("month"), part("day")) {
        (Some(year), Some(month), Some(day)) => format!("{year:04}-{month:02}-{day:02}"),
        (Some(year), Some(month), None) => format!("{year:04}-{month:02}"),
        (Some(year), None, None) => format!("{year:04}"),
        _ => date
            .descendant("string-date")
            .map(Element::own_text)
            .unwrap_or_default(),
    }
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
