//! DocBook XML reader and writer adapters.

pub mod writer;
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tab_options::normalize_source;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, MediaAsset,
    MediaReference, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use folio_core::resource::{ConversionContext, ResolvedResource};
use quick_xml::Reader as XmlReader;
use quick_xml::events::{BytesStart, Event};

#[derive(Clone, Debug, Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<Node>,
}
impl Node {
    fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |n| n.name == name)
    }
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|n| n.name == name)
    }
    fn text_content(&self) -> String {
        let mut s = self.text.clone();
        for c in &self.children {
            s.push_str(&c.text_content());
        }
        s
    }
}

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
        let source = std::str::from_utf8(source).map_err(|e| err(e.to_string()))?;
        let source = normalize_source(
            source,
            options.tab_stop.unwrap_or(4),
            options.preserve_tabs,
            "docbook",
            MAX_XML_BYTES,
        )
        .map_err(err)?;
        let root = parse(&source).map_err(err)?;
        if !matches!(
            root.name.as_str(),
            "book" | "article" | "set" | "chapter" | "section" | "refentry"
        ) {
            return Err(err(format!(
                "unsupported DocBook root element <{}>",
                root.name
            )));
        }
        let mut doc = Document::empty();
        doc.api_version = vec![1, 23, 1, 2];
        let mut titles = Vec::new();
        collect_titles(&root, &mut titles);
        let mut table_column_budget = 0;
        metadata(
            &root,
            &mut doc,
            root.attr("xmlns").is_some(),
            &mut table_column_budget,
        );
        doc.blocks = blocks(&root, 0, &titles, &mut table_column_budget);
        let mut media_references = Vec::new();
        resolve_docbook_media(&mut doc.blocks, context, &mut media_references);
        for (asset, logical_path) in media_references {
            let digest = asset.digest;
            doc.media
                .insert(asset)
                .map_err(|error| err(error.to_string()))?;
            doc.media_references.push(MediaReference {
                logical_path,
                digest,
            });
        }
        Ok(doc)
    }
}
fn resolve_docbook_media(
    blocks: &mut [Block],
    context: &mut ConversionContext,
    media_references: &mut Vec<(MediaAsset, String)>,
) {
    for block in blocks {
        match block {
            Block::Para(inlines) | Block::Plain(inlines) => {
                for inline in inlines {
                    if let Inline::Image(_, _, target) = inline
                        && let Ok(ResolvedResource::Embedded { asset, .. }) =
                            context.resolve(&target.url)
                        && let Some(logical_path) = asset.logical_paths.first().cloned()
                    {
                        media_references.push((asset, logical_path));
                    }
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                resolve_docbook_media(children, context, media_references);
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    resolve_docbook_media(item, context, media_references);
                }
            }
            Block::DefinitionList(items) => {
                for (_, definitions) in items {
                    for definition in definitions {
                        resolve_docbook_media(definition, context, media_references);
                    }
                }
            }
            Block::Table(table) => {
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(
                        table
                            .bodies
                            .iter_mut()
                            .flat_map(|body| body.body_rows.iter_mut()),
                    )
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        resolve_docbook_media(&mut cell.blocks, context, media_references);
                    }
                }
            }
            _ => {}
        }
    }
}

fn err(message: impl Into<String>) -> FormatError {
    FormatError::new("docbook", message)
}
fn local_name(name: &[u8]) -> String {
    let s = std::str::from_utf8(name).unwrap_or_default();
    s.rsplit(':').next().unwrap_or(s).to_ascii_lowercase()
}
const MAX_NODES: usize = 1_000_000;
const MAX_XML_BYTES: usize = 32 * 1024 * 1024;

fn parse(source: &str) -> Result<Node, String> {
    if source.len() > MAX_XML_BYTES {
        return Err("DocBook input exceeds 32 MiB".into());
    }
    let mut reader = XmlReader::from_str(source);
    reader.config_mut().trim_text(false);
    let mut stack = vec![Node::default()];
    let mut node_count = 0usize;
    loop {
        match reader.read_event().map_err(|e| e.to_string())? {
            Event::Start(e) => {
                count_node(&mut node_count)?;
                if stack.len() >= 512 {
                    return Err("DocBook nesting exceeds 512 elements".into());
                }
                stack.push(node_start(&e, reader.decoder())?);
            }
            Event::Empty(e) => {
                count_node(&mut node_count)?;
                let n = node_start(&e, reader.decoder())?;
                stack.last_mut().unwrap().children.push(n);
            }
            Event::End(end) => {
                if stack.len() <= 1 {
                    return Err("unexpected closing element".into());
                }
                if stack
                    .last()
                    .is_some_and(|node| node.name != local_name(end.name().as_ref()))
                {
                    return Err("mismatched DocBook closing element".into());
                }
                let n = stack.pop().unwrap();
                stack.last_mut().unwrap().children.push(n);
            }
            Event::Text(t) => {
                count_node(&mut node_count)?;
                let t = t.decode().map_err(|e| e.to_string())?;
                let t = quick_xml::escape::unescape(&t).map_err(|e| e.to_string())?;
                stack.last_mut().unwrap().children.push(Node {
                    name: "#text".into(),
                    text: t.into_owned(),
                    ..Node::default()
                });
            }
            Event::CData(t) => {
                count_node(&mut node_count)?;
                stack.last_mut().unwrap().children.push(Node {
                    name: "#text".into(),
                    text: t.decode().map_err(|e| e.to_string())?.into_owned(),
                    ..Node::default()
                })
            }
            Event::DocType(_) => return Err("DOCTYPE is not allowed".into()),
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 {
        return Err("unclosed DocBook element".into());
    }
    let mut document = stack.pop().unwrap();
    let roots: Vec<_> = document
        .children
        .drain(..)
        .filter(|n| n.name != "#text" || !n.text.trim().is_empty())
        .collect();
    if roots.len() != 1 || roots[0].name == "#text" {
        return Err("expected exactly one DocBook root element".into());
    }
    let root = roots.into_iter().next().unwrap();
    validate_cals_ranges(&root)?;
    Ok(root)
}
fn count_node(count: &mut usize) -> Result<(), String> {
    *count += 1;
    if *count > MAX_NODES {
        return Err(format!("DocBook node count exceeds {MAX_NODES}"));
    }
    Ok(())
}
fn cals_column(value: &str) -> Result<i64, String> {
    let number = value
        .strip_prefix('c')
        .ok_or_else(|| format!("invalid CALS column name {value:?}"))?
        .parse::<i64>()
        .map_err(|_| format!("invalid CALS column name {value:?}"))?;
    if number <= 0 {
        return Err(format!("invalid CALS column name {value:?}"));
    }
    Ok(number)
}
fn validate_cals_ranges(node: &Node) -> Result<(), String> {
    if node.name == "entry" {
        match (node.attr("namest"), node.attr("nameend")) {
            (Some(start), Some(end)) => {
                let start = cals_column(start)?;
                let end = cals_column(end)?;
                if end < start {
                    return Err("CALS nameend must not precede namest".into());
                }
                end.checked_sub(start)
                    .and_then(|span| span.checked_add(1))
                    .ok_or_else(|| "CALS column span is out of range".to_owned())?;
            }
            (None, None) => {}
            _ => return Err("CALS namest and nameend must be specified together".into()),
        }
    }
    for child in &node.children {
        validate_cals_ranges(child)?;
    }
    Ok(())
}
fn node_start(e: &BytesStart<'_>, decoder: quick_xml::encoding::Decoder) -> Result<Node, String> {
    let mut n = Node {
        name: local_name(e.name().as_ref()),
        ..Node::default()
    };
    for a in e.attributes() {
        let a = a.map_err(|e| e.to_string())?;
        let key = local_name(a.key.as_ref());
        let value = a
            .decoded_and_normalized_value(quick_xml::XmlVersion::Implicit1_0, decoder)
            .map_err(|e| e.to_string())?
            .into_owned();
        n.attrs.push((key, value));
    }
    Ok(n)
}
fn attr(n: &Node) -> Attr {
    Attr {
        identifier: n.attr("id").unwrap_or("").to_owned(),
        classes: Vec::new(),
        key_values: Vec::new(),
    }
}
fn collect_titles(n: &Node, out: &mut Vec<(String, String)>) {
    if let Some(id) = n.attr("id") {
        if let Some(t) = n.child("title") {
            out.push((id.to_owned(), t.text_content().trim().to_owned()));
        }
    }
    for c in &n.children {
        collect_titles(c, out)
    }
}
fn metadata(root: &Node, doc: &mut Document, namespaced: bool, table_column_budget: &mut usize) {
    let title = root
        .child("title")
        .map(|n| n.text_content().trim().to_owned());
    if let Some(t) = title {
        doc.metadata.insert(
            "title".into(),
            folio_core::model::MetaValue::Inlines(text_inlines(&t)),
        );
    }
    let info = root
        .child("info")
        .or_else(|| root.child("bookinfo"))
        .or_else(|| root.child("articleinfo"));
    if let Some(info) = info {
        for key in ["date", "subtitle", "abstract"] {
            if let Some(n) = info.child(key) {
                doc.metadata.insert(
                    key.into(),
                    if key == "abstract" {
                        folio_core::model::MetaValue::Blocks(blocks(n, 0, &[], table_column_budget))
                    } else {
                        folio_core::model::MetaValue::Inlines(inlines(n, &[]))
                    },
                );
            }
        }
        if let Some(a) = info.child("author") {
            let person = a.child("personname").unwrap_or(a);
            let v = if let (Some(first), Some(last)) =
                (person.child("firstname"), person.child("surname"))
            {
                if namespaced {
                    text_inlines(&format!("{}{}", first.text_content(), last.text_content()))
                } else {
                    let mut name = inlines(first, &[]);
                    name.push(Inline::Space);
                    name.extend(inlines(last, &[]));
                    name
                }
            } else {
                inlines(person, &[])
            };
            if !v.is_empty() {
                doc.metadata
                    .insert("author".into(), folio_core::model::MetaValue::Inlines(v));
            }
        }
    }
}
fn blocks(
    n: &Node,
    depth: usize,
    titles: &[(String, String)],
    table_column_budget: &mut usize,
) -> Vec<Block> {
    let mut out = Vec::new();
    if depth > 48 {
        return out;
    }
    for c in &n.children {
        match c.name.as_str() {
            "title" | "info" | "bookinfo" | "articleinfo" | "author" | "personname" | "date"
            | "subtitle" | "abstract" | "caption" => {}
            "chapter" | "appendix" | "preface" | "part" | "section" | "sect1" | "sect2"
            | "sect3" | "sect4" | "sect5" | "simplesect" | "refsection" => {
                let level = depth_for(&c.name, depth);
                if let Some(t) = c.child("title") {
                    out.push(Block::Header(level, attr(c), inlines(t, titles)));
                }
                out.extend(blocks(c, depth + 1, titles, table_column_budget));
            }
            "para" | "simpara" => out.push(Block::Para(inlines(c, titles))),
            "note" | "tip" | "important" | "warning" | "caution" => {
                let mut content = Vec::new();
                let title_attr = Attr {
                    identifier: String::new(),
                    classes: vec!["title".into()],
                    key_values: Vec::new(),
                };
                if let Some(title) = c.child("title") {
                    content.push(Block::Div(
                        title_attr,
                        vec![Block::Plain(inlines(title, titles))],
                    ));
                } else {
                    content.push(Block::Div(title_attr, Vec::new()));
                }
                content.extend(blocks(c, depth + 1, titles, table_column_budget));
                let mut admonition_attr = Attr::empty();
                admonition_attr.classes.push(c.name.clone());
                out.push(Block::Div(admonition_attr, content));
            }
            "programlisting" | "screen" | "literallayout" => {
                let mut a = Attr::empty();
                if let Some(l) = c.attr("language") {
                    a.classes.push(l.into());
                }
                out.push(Block::CodeBlock(a, c.text_content()));
            }
            "itemizedlist" => out.push(Block::BulletList(
                c.children_named("listitem")
                    .map(|i| blocks(i, depth + 1, titles, table_column_budget))
                    .collect(),
            )),
            "orderedlist" => out.push(Block::OrderedList(
                folio_core::model::ListAttributes {
                    start: c
                        .attr("startingnumber")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(1),
                    style: folio_core::model::ListNumberStyle::Decimal,
                    delimiter: folio_core::model::ListNumberDelimiter::Period,
                },
                c.children_named("listitem")
                    .map(|i| blocks(i, depth + 1, titles, table_column_budget))
                    .collect(),
            )),
            "blockquote" => out.push(Block::BlockQuote(blocks(
                c,
                depth + 1,
                titles,
                table_column_budget,
            ))),
            "mediaobject" | "inlinemediaobject" => {
                if let Some(path) = c.descendant_attr("fileref") {
                    let alt = c
                        .descendant("phrase")
                        .map(|p| p.text_content())
                        .unwrap_or_default();
                    out.push(Block::Para(vec![Inline::Image(
                        Attr::empty(),
                        text_inlines(&alt),
                        Target {
                            url: path.into(),
                            title: String::new(),
                        },
                    )]));
                }
            }
            "table" | "informaltable" => {
                if let Some(t) = table(c, titles, table_column_budget) {
                    out.push(Block::Table(Box::new(t)))
                }
            }
            "formalpara" => out.extend(blocks(c, depth + 1, titles, table_column_budget)),
            "bridgehead" => out.push(Block::Header(
                depth_for("section", depth),
                attr(c),
                inlines(c.child("title").unwrap_or(c), titles),
            )),
            _ => out.extend(blocks(c, depth + 1, titles, table_column_budget)),
        }
    }
    out
}
trait Desc {
    fn descendant(&self, name: &str) -> Option<&Node>;
    fn descendant_attr(&self, name: &str) -> Option<&str>;
}
impl Desc for Node {
    fn descendant(&self, name: &str) -> Option<&Node> {
        if self.name == name {
            return Some(self);
        }
        self.children.iter().find_map(|n| n.descendant(name))
    }
    fn descendant_attr(&self, name: &str) -> Option<&str> {
        self.attr(name)
            .or_else(|| self.children.iter().find_map(|n| n.descendant_attr(name)))
    }
}
fn depth_for(name: &str, depth: usize) -> i64 {
    match name {
        "chapter" | "appendix" | "preface" | "part" => 1,
        "sect1" => 1,
        "sect2" => 2,
        "sect3" => 3,
        "sect4" => 4,
        "sect5" => 5,
        _ => (depth + 1).clamp(1, 6) as i64,
    }
}
fn text_inlines(s: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut word = String::new();
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !word.is_empty() {
                out.push(Inline::Str(std::mem::take(&mut word)));
            }
            if !matches!(out.last(), Some(Inline::Space)) {
                out.push(Inline::Space);
            }
        } else {
            word.push(ch);
        }
    }
    if !word.is_empty() {
        out.push(Inline::Str(word));
    }
    out
}
fn inlines(n: &Node, titles: &[(String, String)]) -> Vec<Inline> {
    let mut out = Vec::new();
    for c in &n.children {
        if c.name == "#text" {
            out.extend(text_inlines(&c.text));
            continue;
        }
        let mut inner = inlines(c, titles);
        match c.name.as_str() {
            "emphasis" => {
                inner = if c.attr("role") == Some("bold") {
                    vec![Inline::Strong(inner)]
                } else {
                    vec![Inline::Emph(inner)]
                }
            }
            "literal" | "code" | "filename" | "command" => {
                inner = vec![Inline::Code(Attr::empty(), c.text_content())]
            }
            "link" | "ulink" => {
                let url = c
                    .attr("href")
                    .or_else(|| c.attr("url"))
                    .map(str::to_owned)
                    .or_else(|| c.attr("linkend").map(|x| format!("#{x}")))
                    .unwrap_or_default();
                inner = vec![Inline::Link(
                    Attr::empty(),
                    inner,
                    Target {
                        url,
                        title: String::new(),
                    },
                )]
            }
            "xref" => {
                let id = c.attr("linkend").unwrap_or("");
                let label = titles
                    .iter()
                    .find(|(i, _)| i == id)
                    .map(|(_, t)| t.as_str())
                    .unwrap_or(id);
                inner = vec![Inline::Link(
                    Attr::empty(),
                    text_inlines(label),
                    Target {
                        url: format!("#{id}"),
                        title: String::new(),
                    },
                )]
            }
            "inlinemediaobject" => {
                if let Some(path) = c.descendant_attr("fileref") {
                    let alt = c
                        .descendant("phrase")
                        .map(Node::text_content)
                        .unwrap_or_default();
                    inner = vec![Inline::Image(
                        Attr::empty(),
                        text_inlines(&alt),
                        Target {
                            url: path.into(),
                            title: String::new(),
                        },
                    )];
                }
            }
            "subscript" => inner = vec![Inline::Subscript(inner)],
            "superscript" => inner = vec![Inline::Superscript(inner)],
            "phrase" | "titleabbrev" => {}
            _ => {}
        }
        out.extend(inner);
    }
    while matches!(out.first(), Some(Inline::Space)) {
        out.remove(0);
    }
    while matches!(out.last(), Some(Inline::Space)) {
        out.pop();
    }
    out
}
// DocBook's declared column count must not let a tiny input allocate an unbounded vector.
// Counts above this limit (including malformed and overflowing values) are treated as unspecified.
const MAX_DOCBOOK_TABLE_COLUMNS: usize = 4096;
// Bound all ColumnSpec allocations across a document, not only each individual table.
const MAX_DOCBOOK_DOCUMENT_COLUMNS: usize = 65_536;

fn table(
    n: &Node,
    titles: &[(String, String)],
    document_column_budget: &mut usize,
) -> Option<Table> {
    let group = n.descendant("tgroup")?;
    let cols = group
        .attr("cols")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&cols| cols <= MAX_DOCBOOK_TABLE_COLUMNS)
        .unwrap_or(0);
    let remaining = MAX_DOCBOOK_DOCUMENT_COLUMNS.checked_sub(*document_column_budget)?;
    if cols > remaining {
        return None;
    }
    *document_column_budget += cols;
    let mut specs = vec![
        ColumnSpec {
            alignment: Alignment::Default,
            width: None
        };
        cols
    ];
    for cs in group.children_named("colspec") {
        if let Some(i) = cs
            .attr("colname")
            .and_then(|v| v.trim_start_matches("c").parse::<usize>().ok())
            .and_then(|v| v.checked_sub(1))
        {
            if i < specs.len() {
                if cs.attr("align") == Some("right") {
                    specs[i].alignment = Alignment::Right
                } else if cs.attr("align") == Some("center") {
                    specs[i].alignment = Alignment::Center
                }
            }
        }
    }
    let rows = |parent: &Node| {
        parent
            .children_named("row")
            .map(|r| Row {
                attr: Attr::empty(),
                cells: r
                    .children_named("entry")
                    .map(|e| {
                        let span = if let (Some(a), Some(b)) = (e.attr("namest"), e.attr("nameend"))
                        {
                            cals_column(b).expect("CALS ranges are validated during parsing")
                                - cals_column(a).expect("CALS ranges are validated during parsing")
                                + 1
                        } else {
                            1
                        };
                        Cell {
                            attr: Attr::empty(),
                            alignment: match e.attr("align") {
                                Some("left") => Alignment::Left,
                                Some("right") => Alignment::Right,
                                Some("center") => Alignment::Center,
                                _ => Alignment::Default,
                            },
                            row_span: 1,
                            column_span: span,
                            blocks: vec![Block::Plain(inlines(e, titles))],
                        }
                    })
                    .collect(),
            })
            .collect::<Vec<_>>()
    };
    let head = group.child("thead").map(&rows).unwrap_or_default();
    let body = group.child("tbody").map(&rows).unwrap_or_default();
    Some(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: n
                .child("title")
                .map(|t| vec![Block::Plain(inlines(t, titles))])
                .unwrap_or_default(),
        },
        columns: specs,
        head: TableHead {
            attr: Attr::empty(),
            rows: head,
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: body,
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    })
}
