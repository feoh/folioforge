//! DocBook 4 and 5 input.

use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tab_options::normalize_source;
use crate::xml_tree::{
    Content, CopyBudget, Element, Inlines, MATHML, MAX_XML_BYTES, parse_with_html_entities,
    trimmed, words,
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

// Pandoc knows an element as a block, as text or as information about the
// document, and names one that it does not know at the place where it stands.
// The lists are those of Pandoc: some elements that this reader knows are not
// in them.

/// Elements that Pandoc knows as blocks, in order.
const KNOWN_BLOCKS: &[&str] = &[
    "abstract",
    "ackno",
    "answer",
    "appendix",
    "article",
    "articleinfo",
    "bibliodiv",
    "biblioentry",
    "bibliography",
    "bibliomisc",
    "bibliomixed",
    "blockquote",
    "book",
    "bookinfo",
    "bridgehead",
    "calloutlist",
    "caution",
    "chapter",
    "danger",
    "epigraph",
    "equation",
    "example",
    "figure",
    "formalpara",
    "glossary",
    "glossdiv",
    "glosslist",
    "glosssee",
    "glossseealso",
    "important",
    "info",
    "informalequation",
    "informalexample",
    "informalfigure",
    "informaltable",
    "itemizedlist",
    "linegroup",
    "literallayout",
    "mediaobject",
    "note",
    "orderedlist",
    "para",
    "part",
    "preface",
    "procedure",
    "programlisting",
    "qandadiv",
    "question",
    "refsect1",
    "refsect2",
    "refsect3",
    "refsection",
    "screen",
    "sect1",
    "sect2",
    "sect3",
    "sect4",
    "sect5",
    "section",
    "sidebar",
    "simpara",
    "simplesect",
    "substeps",
    "subtitle",
    "table",
    "tip",
    "title",
    "variablelist",
    "warning",
];

/// Elements that Pandoc knows as text, in order.
const KNOWN_INLINES: &[&str] = &[
    "anchor",
    "citerefentry",
    "classname",
    "code",
    "command",
    "computeroutput",
    "constant",
    "email",
    "emphasis",
    "envar",
    "equation",
    "filename",
    "footnote",
    "foreignphrase",
    "function",
    "indexterm",
    "informalequation",
    "inlineequation",
    "inlinemediaobject",
    "keycap",
    "keycombo",
    "link",
    "literal",
    "markup",
    "menuchoice",
    "option",
    "optional",
    "parameter",
    "phrase",
    "prompt",
    "quote",
    "replaceable",
    "segmentedlist",
    "simplelist",
    "subscript",
    "superscript",
    "symbol",
    "systemitem",
    "title",
    "type",
    "ulink",
    "uri",
    "userinput",
    "varargs",
    "varname",
    "wordasword",
    "xref",
];

/// Information about a document that Pandoc names as ignored, in order. It says
/// nothing of any other field that it does not use.
const IGNORED_FIELDS: &[&str] = &[
    "annotation",
    "artpagenums",
    "authorinitials",
    "bibliocoverage",
    "biblioid",
    "bibliomisc",
    "bibliomset",
    "bibliorelation",
    "biblioset",
    "bibliosource",
    "collab",
    "confgroup",
    "contractnum",
    "contractsponsor",
    "cover",
    "edition",
    "editor",
    "extendedlink",
    "issuenum",
    "itermset",
    "keywordset",
    "legalnotice",
    "mediaobject",
    "org",
    "orgname",
    "othercredit",
    "pagenums",
    "printhistory",
    "productname",
    "productnumber",
    "pubdate",
    "publisher",
    "publishername",
    "revhistory",
    "seriesvolnums",
    "subjectset",
    "titleabbrev",
    "volumenum",
];

#[derive(Clone, Copy, Debug, Default)]
pub struct DocBookReader;

impl Reader for DocBookReader {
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
        let limits = context.validation_limits();
        let content = parse_with_html_entities(&source, limits).map_err(error)?;
        let mut identified = HashMap::new();
        for child in &content {
            if let Content::Element(element) = child {
                index_identifiers(element, &mut identified);
            }
        }
        let mut reader = DocBook {
            identified,
            metadata: BTreeMap::new(),
            fields_count: true,
            in_field: false,
            verbatim: false,
            copies: CopyBudget::new(limits.max_nodes),
            is_book: false,
            level: 0,
            quote: QuoteType::DoubleQuote,
            error: None,
            ignored: context.wants_information().then(Vec::new),
        };
        let mut blocks = Vec::new();
        for child in &content {
            blocks.extend(reader.block(child));
        }
        if let Some(message) = reader.error {
            return Err(error(message));
        }
        for name in reader.ignored.into_iter().flatten() {
            context.inform(format!("Ignored element {name}"));
        }
        // Parts are above level one, so everything moves down below them.
        let mut shallowest = 1;
        visit_headings(&mut blocks, &mut |level| {
            shallowest = shallowest.min(*level)
        });
        if shallowest < 1 {
            visit_headings(&mut blocks, &mut |level| *level += 1 - shallowest);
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
    // Elements without an identifier answer to an empty one.
    identified.entry(element.value("id")).or_insert(element);
    for child in element.elements() {
        index_identifiers(child, identified);
    }
}

/// Visit the level of every heading, wherever it is.
fn visit_headings(blocks: &mut [Block], visit: &mut impl FnMut(&mut i64)) {
    for block in blocks {
        match block {
            Block::Header(level, _, inlines) => {
                visit(level);
                visit_note_headings(inlines, visit);
            }
            Block::Plain(inlines) | Block::Para(inlines) => visit_note_headings(inlines, visit),
            Block::LineBlock(lines) => {
                for line in lines {
                    visit_note_headings(line, visit);
                }
            }
            Block::Div(_, children) | Block::BlockQuote(children) => {
                visit_headings(children, visit);
            }
            Block::Figure(_, caption, children) => {
                visit_headings(&mut caption.long, visit);
                visit_headings(children, visit);
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    visit_headings(item, visit);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    visit_note_headings(term, visit);
                    for definition in definitions {
                        visit_headings(definition, visit);
                    }
                }
            }
            Block::Table(table) => {
                visit_headings(&mut table.caption.long, visit);
                let rows = table.head.rows.iter_mut().chain(
                    table
                        .bodies
                        .iter_mut()
                        .flat_map(|body| body.body_rows.iter_mut()),
                );
                for cell in rows.flat_map(|row| &mut row.cells) {
                    visit_headings(&mut cell.blocks, visit);
                }
            }
            Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
        }
    }
}

fn visit_note_headings(inlines: &mut [Inline], visit: &mut impl FnMut(&mut i64)) {
    for inline in inlines {
        match inline {
            Inline::Note(blocks) => visit_headings(blocks, visit),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::Quoted(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => visit_note_headings(children, visit),
            _ => {}
        }
    }
}

struct DocBook<'a> {
    identified: HashMap<&'a str, &'a Element>,
    metadata: BTreeMap<String, MetaValue>,
    /// Whether the fields of an article or book here are those of the document:
    /// at the top and directly inside another one, also in a paragraph
    /// or footnote there.
    fields_count: bool,
    /// Inside a field of the document. Most fields are read again as text, so
    /// that fields inside each other would double the work at each level.
    in_field: bool,
    /// Whether spaces and line ends in text are kept.
    verbatim: bool,
    copies: CopyBudget,
    is_book: bool,
    /// Level of the enclosing section.
    level: i64,
    quote: QuoteType,
    error: Option<String>,
    /// Names of the elements that Pandoc says it ignores; only on request.
    ignored: Option<Vec<String>>,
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

/// The title of a section, which may be in its `info` element.
fn title_element(element: &Element) -> Option<&Element> {
    element.child("title").or_else(|| {
        element
            .child("info")
            .and_then(|information| information.child("title"))
    })
}

/// Elements with information about the document they are directly inside.
fn is_document_information(name: &str) -> bool {
    matches!(name, "info" | "articleinfo" | "bookinfo")
}

/// Elements that show nothing in the text.
fn is_hidden(name: &str) -> bool {
    is_document_information(name)
        || matches!(
            name,
            "toc"
                | "index"
                | "area"
                | "areaset"
                | "areaspec"
                | "title"
                | "subtitle"
                | "titleabbrev"
                | "caption"
                | "attribution"
                | "authorinitials"
                | "bibliodiv"
                | "chapterinfo"
                | "appendixinfo"
                | "partinfo"
                | "glossaryinfo"
                | "sectioninfo"
                | "sect1info"
                | "sect2info"
                | "sect3info"
                | "sect4info"
                | "sect5info"
                | "refsect1info"
                | "refsect2info"
                | "refsect3info"
        )
}

/// Elements that interrupt a paragraph they appear in.
fn is_block(name: &str) -> bool {
    is_hidden(name)
        || matches!(
            name,
            "article"
                | "book"
                | "bibliomisc"
                | "substeps"
                | "para"
                | "formalpara"
                | "simpara"
                | "ackno"
                | "epigraph"
                | "blockquote"
                | "bibliography"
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
                | "part"
        )
}

/// Keep a role, unless something further inside already has one.
fn add_role(attr: &mut Attr, role: &str) {
    if attr.key_values.iter().all(|(name, _)| name != "role") {
        attr.key_values.push(("role".into(), role.to_owned()));
    }
}

fn wrapper(role: &str) -> Attr {
    Attr {
        key_values: vec![
            ("wrapper".into(), "1".into()),
            ("role".into(), role.to_owned()),
        ],
        ..Attr::empty()
    }
}

/// Elements whose role only their heading keeps.
fn is_section(name: &str) -> bool {
    matches!(
        name,
        "bibliography"
            | "bibliodiv"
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
            | "qandadiv"
    )
}

impl DocBook<'_> {
    fn note_ignored(&mut self, name: &str) {
        if let Some(ignored) = &mut self.ignored {
            ignored.push(name.to_owned());
        }
    }

    fn ignored_count(&self) -> usize {
        self.ignored.as_ref().map_or(0, Vec::len)
    }

    /// Read something that Pandoc reads before what has been read since `start`,
    /// and put the names of its ignored elements there.
    fn read_before<T>(&mut self, start: usize, read: impl FnOnce(&mut Self) -> T) -> T {
        let middle = self.ignored_count();
        let result = read(self);
        if let Some(ignored) = &mut self.ignored {
            ignored[start..].rotate_left(middle - start);
        }
        result
    }

    /// Whether content that stands elsewhere may be repeated once more.
    fn may_copy(&mut self, what: &str, nodes: usize, bytes: usize) -> bool {
        match self.copies.charge(nodes, bytes) {
            Ok(()) => true,
            Err(message) => {
                self.error = Some(format!("{what} {message}"));
                false
            }
        }
    }

    fn content_blocks(&mut self, element: &Element) -> Vec<Block> {
        let outer = self.fields_count;
        self.fields_count = match element.name.as_str() {
            "article" | "book" => !self.in_field,
            "footnote" => outer,
            _ => false,
        };
        let blocks = element
            .children
            .iter()
            .flat_map(|child| self.block(child))
            .collect();
        self.fields_count = outer;
        blocks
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
        if let Some(role) = element.attribute("role") {
            let shown = if is_section(&element.name) {
                1
            } else {
                blocks.len()
            };
            let shown = shown.min(blocks.len());
            if !self.may_copy("role", shown, role.len().saturating_mul(shown)) {
                return blocks;
            }
            for block in blocks.iter_mut().take(shown) {
                match block {
                    Block::Div(attr, _) | Block::Header(_, attr, _) | Block::CodeBlock(attr, _) => {
                        add_role(attr, role);
                    }
                    Block::Table(table) => add_role(&mut table.attr, role),
                    other => {
                        let inner = std::mem::replace(other, Block::HorizontalRule);
                        *other = Block::Div(wrapper(role), vec![inner]);
                    }
                }
            }
        }
        if let Some(Block::Header(_, attr, _)) = blocks.first_mut()
            && let Some(short) = element.child("titleabbrev")
        {
            attr.key_values.push(("titleabbrev".into(), short.text()));
        }
        blocks
    }

    fn element_blocks(&mut self, element: &Element) -> Vec<Block> {
        let name = element.name.as_str();
        if self.ignored.is_some() && KNOWN_BLOCKS.binary_search(&name).is_err() {
            self.note_ignored(name);
        }
        let start = self.ignored_count();
        match name {
            "bibliodiv" if element.child("title").is_some() => self.section(element, 1),
            _ if is_hidden(name) => Vec::new(),
            "para" | "simpara" | "ackno" | "biblioentry" | "bibliomisc" | "bibliomixed" => {
                self.mixed(element, Block::Para)
            }
            "formalpara" => self.titled_division(element, "formalpara", false),
            "important" | "caution" | "note" | "tip" | "warning" | "danger" => {
                self.titled_division(element, name, true)
            }
            "sidebar" | "example" => self.titled_division(element, name, false),
            "informalexample" => {
                let attr = Attr {
                    classes: vec![name.to_owned()],
                    ..Attr::empty()
                };
                vec![Block::Div(attr, self.content_blocks(element))]
            }
            "blockquote" | "epigraph" => self.quotation(element),
            "abstract" => {
                vec![Block::BlockQuote(self.content_blocks(element))]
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
            "sect1" | "refsect1" => self.section(element, 1),
            "sect2" | "refsect2" => self.section(element, 2),
            "sect3" | "refsect3" => self.section(element, 3),
            "sect4" => self.section(element, 4),
            "sect5" => self.section(element, 5),
            "section" | "refsection" | "qandadiv" => self.nested_section(element, false),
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
                inlines.extend(trimmed(self.content_inlines(element)));
                inlines.push(Inline::Str(".".into()));
                vec![Block::Para(inlines.0)]
            }
            "glossdiv" | "glosslist" => {
                let entries = element
                    .named("glossentry")
                    .map(|entry| {
                        let term = self.terms(entry, "glossterm");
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
                self.titled(element, Block::BulletList(items), start)
            }
            "itemizedlist" => {
                let items = self.items(element, "listitem");
                self.titled(element, Block::BulletList(items), start)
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
                self.titled(element, Block::OrderedList(attributes, items), start)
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
            "article" | "book" => {
                self.is_book |= name == "book";
                if self.fields_count {
                    for child in element.elements() {
                        self.metadata_field(child);
                    }
                }
                // Fields inside an information element take precedence.
                for information in element
                    .elements()
                    .filter(|child| is_document_information(&child.name))
                {
                    for child in information.elements() {
                        self.metadata_field(child);
                    }
                }
                self.content_blocks(element)
            }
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
            .map(|title| trimmed(self.content_inlines(title)))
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
        let title = element.child("title");
        if title.is_some() || always_titled {
            blocks.push(self.title_division(title));
        }
        blocks.extend(self.content_blocks(element));
        vec![Block::Div(class_attr(element, class), blocks)]
    }

    /// Put a title above a block that cannot hold one, which has been read since
    /// `start`.
    fn titled(&mut self, element: &Element, block: Block, start: usize) -> Vec<Block> {
        match element.child("title") {
            Some(title) => {
                let title = self.read_before(start, |reader| reader.title_division(Some(title)));
                vec![Block::Div(identifier_attr(element), vec![title, block])]
            }
            None => vec![block],
        }
    }

    fn quotation(&mut self, element: &Element) -> Vec<Block> {
        let start = self.ignored_count();
        let mut blocks = self.content_blocks(element);
        if let Some(attribution) = element.child("attribution") {
            let mut inlines = Inlines::from(vec![Inline::Str("— ".into())]);
            inlines.extend(self.read_before(start, |reader| reader.content_inlines(attribution)));
            blocks.push(Block::Para(inlines.0));
        }
        let quotation = Block::BlockQuote(blocks);
        if element.name == "blockquote" {
            self.titled(element, quotation, start)
        } else {
            vec![quotation]
        }
    }

    fn nested_section(&mut self, element: &Element, unnumbered: bool) -> Vec<Block> {
        self.section_at(element, self.level + 1, unnumbered)
    }

    fn section(&mut self, element: &Element, level: i64) -> Vec<Block> {
        self.section_at(element, level, false)
    }

    fn section_at(&mut self, element: &Element, level: i64, unnumbered: bool) -> Vec<Block> {
        let title = title_element(element)
            .map(|title| trimmed(self.content_inlines(title)))
            .unwrap_or_default();
        let mut attr = identifier_attr(element);
        if unnumbered {
            attr.classes.push("unnumbered".into());
        }
        let shown = if level == 0 {
            1
        } else {
            level + i64::from(self.is_book)
        };
        self.level = level;
        let mut blocks = vec![Block::Header(shown, attr, title)];
        blocks.extend(self.content_blocks(element));
        // As in Pandoc, not the level before when a section skips levels.
        self.level = level - 1;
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
        let compact = name == "listitem" && element.value("spacing") == "compact";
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

    fn terms(&mut self, entry: &Element, name: &str) -> Vec<Inline> {
        let mut terms = Inlines::default();
        for (index, term) in entry.named(name).enumerate() {
            if index > 0 {
                terms.push(Inline::Str("; ".into()));
            }
            terms.extend(trimmed(self.content_inlines(term)));
        }
        terms.0
    }

    fn definition(&mut self, entry: &Element) -> (Vec<Inline>, Vec<Vec<Block>>) {
        let term = self.terms(entry, "term");
        let definitions = entry
            .named("listitem")
            .map(|item| self.content_blocks(item))
            .collect();
        (term, definitions)
    }

    fn figure(&mut self, element: &Element) -> Block {
        let caption = element
            .child("title")
            .map(|title| trimmed(self.content_inlines(title)))
            .filter(|title| !title.is_empty())
            .map(|title| vec![Block::Plain(title)])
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
        let object = element.descendant("imageobject");
        let data = object.and_then(|object| object.descendant("imagedata"));
        let title = object
            .and_then(|object| object.child("objectinfo"))
            .and_then(|information| information.child("title"))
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
        let alternate = element
            .elements()
            .find(|child| matches!(child.name.as_str(), "alt" | "textobject" | "caption"))
            .map(|description| trimmed(self.content_inlines(description)))
            .unwrap_or_default();
        Inline::Image(attr, alternate, Target { url, title })
    }

    /// Lines of text. Line ends inside formatted text stay line breaks.
    fn lines(&mut self, element: &Element) -> Vec<Vec<Inline>> {
        let outer = std::mem::replace(&mut self.verbatim, true);
        let inlines = self.content_inlines(element);
        self.verbatim = outer;
        let mut lines = vec![Vec::new()];
        for inline in inlines {
            match (inline, lines.last_mut()) {
                (Inline::LineBreak, _) => lines.push(Vec::new()),
                (inline, Some(line)) => line.push(inline),
                (_, None) => {}
            }
        }
        lines
    }

    fn table(&mut self, element: &Element) -> Vec<Block> {
        let caption = element
            .elements()
            .find(|child| matches!(child.name.as_str(), "title" | "caption"))
            .map(|title| trimmed(self.content_inlines(title)))
            .filter(|title| !title.is_empty())
            .map(|title| vec![Block::Plain(title)])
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
        let widest_row = head_rows
            .iter()
            .chain(&body_rows)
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
        if columns.saturating_mul(head_rows.len() + body_rows.len()) > MAX_TABLE_CELLS {
            self.error = Some(format!("table grid exceeds {MAX_TABLE_CELLS} cells"));
            return Vec::new();
        }
        if !crate::table_fill::may_fill(head_rows.len() + body_rows.len(), columns) {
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
        let mut attr = Attr {
            classes: element
                .value("class")
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            ..identifier_attr(element)
        };
        if let Some(style) = element.attribute("tabstyle") {
            attr.key_values
                .push(("custom-style".into(), style.to_owned()));
        }
        vec![Block::Table(Box::new(Table {
            attr,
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
            if child.name == "math" && *child.namespace == *MATHML && !child.prefix.is_empty() {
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
            Content::Text(text) if self.verbatim => return verbatim_words(text),
            Content::Text(text) => return words(text),
            Content::Element(element) => element,
        };
        let mut inlines = self.element_inlines(element);
        if element.name == "emphasis" {
            return inlines;
        }
        let Some(role) = element.attribute("role") else {
            return inlines;
        };
        let bytes = role.len().saturating_mul(inlines.len());
        if !self.may_copy("role", inlines.len(), bytes) {
            return inlines;
        }
        for inline in &mut inlines {
            match inline {
                Inline::Code(attr, _)
                | Inline::Link(attr, _, _)
                | Inline::Image(attr, _, _)
                | Inline::Span(attr, _) => add_role(attr, role),
                other => {
                    let inner = std::mem::replace(other, Inline::Space);
                    *other = Inline::Span(wrapper(role), vec![inner]);
                }
            }
        }
        inlines
    }

    fn element_inlines(&mut self, element: &Element) -> Vec<Inline> {
        let name = element.name.as_str();
        if self.ignored.is_some() && KNOWN_INLINES.binary_search(&name).is_err() {
            self.note_ignored(name);
        }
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
                let mut attr = class_attr(element, "indexterm");
                attr.classes
                    .extend(element.value("role").split_whitespace().map(str::to_owned));
                for name in ["role", "significance", "startref", "scope", "class"] {
                    if let Some(value) = element.attribute(name) {
                        attr.key_values.push((name.into(), value.to_owned()));
                    }
                }
                vec![Inline::Span(attr, Vec::new())]
            }
            "equation" | "informalequation" => self.equations(element, MathType::DisplayMath),
            "inlineequation" => self.equations(element, MathType::InlineMath),
            "subscript" => vec![Inline::Subscript(self.content_inlines(element))],
            "superscript" => vec![Inline::Superscript(self.content_inlines(element))],
            "inlinemediaobject" => vec![self.image(element)],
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
            | "prompt" | "symbol" | "systemitem" | "type" | "userinput" | "varname" => {
                let mut attr = identifier_attr(element);
                if let Some(language) = element.attribute("language") {
                    attr.classes.push(language.to_owned());
                }
                let text = element.text();
                let words: Vec<&str> = text.split_whitespace().collect();
                vec![Inline::Code(attr, words.join(" "))]
            }
            "keycombo" => class_span("keycombo", self.joined(&element.children, &words("+"))),
            "menuchoice" => {
                let choices = element.children.iter().filter(|child| {
                    matches!(child, Content::Element(choice) if matches!(
                        choice.name.as_str(),
                        "guimenu" | "guisubmenu" | "guimenuitem"
                    ))
                });
                class_span("menuchoice", self.joined(choices, &words(" > ")))
            }
            "keycap" => vec![Inline::Str(element.own_text())],
            "varargs" => vec![Inline::Code(Attr::empty(), "(...)".into())],
            "affiliation" => Vec::new(),
            "citerefentry" => {
                let part = |name: &str| element.child(name).map(Element::own_text);
                let mut text = part("refentrytitle").unwrap_or_default();
                if let Some(volume) = part("manvolnum") {
                    text.push_str(&format!("({volume})"));
                }
                let attr = Attr {
                    classes: vec!["citerefentry".into()],
                    ..Attr::empty()
                };
                vec![Inline::Code(attr, text)]
            }
            "xref" => vec![self.cross_reference(element)],
            "email" => {
                let address = element.own_text();
                vec![link(
                    Attr::empty(),
                    vec![Inline::Str(address.clone())],
                    format!("mailto:{address}"),
                )]
            }
            "uri" => {
                let address = element.own_text();
                let content = vec![Inline::Str(address.clone())];
                vec![link(Attr::empty(), content, address)]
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
                    ..identifier_attr(element)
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
            "title" => Vec::new(),
            "replaceable" => self.bracketed(element, "<", ">"),
            "optional" => self.bracketed(element, "[", "]"),
            _ => self.content_inlines(element),
        }
    }

    fn bracketed(&mut self, element: &Element, open: &str, close: &str) -> Vec<Inline> {
        let mut inlines = Inlines::from(vec![Inline::Str(open.into())]);
        inlines.extend(trimmed(self.content_inlines(element)));
        inlines.push(Inline::Str(close.into()));
        inlines.0
    }

    fn joined<'c>(
        &mut self,
        parts: impl IntoIterator<Item = &'c Content>,
        separator: &[Inline],
    ) -> Vec<Inline> {
        let mut inlines = Inlines::default();
        for (index, part) in parts.into_iter().enumerate() {
            if index > 0 {
                inlines.extend(separator.to_vec());
            }
            inlines.extend(self.inline(part));
        }
        inlines.0
    }

    fn segmented_list(&mut self, element: &Element) -> Vec<Inline> {
        let mut inlines = Inlines::from(vec![Inline::LineBreak]);
        if let Some(title) = element.child("title") {
            let title = trimmed(self.content_inlines(title));
            if !title.is_empty() {
                inlines.push(Inline::Strong(title));
                inlines.push(Inline::LineBreak);
            }
        }
        let titles: Vec<(Vec<Inline>, usize)> = element
            .named("segtitle")
            .map(|title| {
                let bytes = title.text().len();
                let mut title = Inlines::from(trimmed(self.content_inlines(title)));
                title.push(Inline::Str(":".into()));
                (title.0, bytes)
            })
            .collect();
        for item in element.named("seglistitem") {
            for ((title, bytes), segment) in titles.iter().zip(item.named("seg")) {
                if !self.may_copy("segment title", title.len(), *bytes) {
                    return Vec::new();
                }
                inlines.push(Inline::Strong(title.clone()));
                inlines.push(Inline::Space);
                inlines.extend(self.content_inlines(segment));
                inlines.push(Inline::LineBreak);
            }
        }
        inlines.0
    }

    fn cross_reference(&mut self, element: &Element) -> Inline {
        let target = element.value("linkend");
        if self.error.is_some() {
            // Labels can be long; do not copy more of them in vain.
            return link(Attr::empty(), Vec::new(), String::new());
        }
        let end_term = element
            .attribute("endterm")
            .and_then(|term| self.identified.get(term))
            .map(|term| term.own_text());
        let label = end_term.unwrap_or_else(|| {
            self.identified
                .get(target)
                .map_or_else(|| "???".into(), |element| reference_label(element))
        });
        let content = if self.may_copy("reference label", 1, label.len()) {
            words(&label)
        } else {
            Vec::new()
        };
        link(Attr::empty(), content, format!("#{target}"))
    }

    fn metadata_field(&mut self, element: &Element) {
        let outer = (self.fields_count, self.in_field);
        (self.fields_count, self.in_field) = (false, true);
        self.read_metadata_field(element);
        (self.fields_count, self.in_field) = outer;
    }

    fn read_metadata_field(&mut self, element: &Element) {
        let field = element.name.as_str();
        let (field, value) = match field {
            "title" | "subtitle" | "date" | "releaseinfo" | "address" | "copyright"
            | "abstract" => {
                let has_blocks = element.elements().any(|child| is_block(&child.name));
                let value = if has_blocks {
                    MetaValue::Blocks(self.content_blocks(element))
                } else {
                    MetaValue::Inlines(trimmed(self.content_inlines(element)))
                };
                (field, value)
            }
            "author" => (field, MetaValue::Inlines(self.author(element))),
            "authorgroup" => {
                let authors = element
                    .named("author")
                    .map(|author| MetaValue::Inlines(self.author(author)))
                    .collect();
                ("author", MetaValue::List(authors))
            }
            _ => {
                if IGNORED_FIELDS.binary_search(&field).is_ok() {
                    self.note_ignored(field);
                }
                return;
            }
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
        trimmed(inlines.0)
    }
}

/// Text whose spaces do not break and whose line ends do.
fn verbatim_words(text: &str) -> Vec<Inline> {
    let mut inlines = Vec::new();
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            inlines.push(Inline::LineBreak);
        }
        inlines.push(Inline::Str(line.replace(' ', "\u{a0}")));
    }
    inlines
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
