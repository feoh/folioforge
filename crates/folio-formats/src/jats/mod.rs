//! JATS article and BITS book adapters.
mod writer;
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tab_options::normalize_source;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColumnSpec, Document, Inline,
    MathType, MediaAsset, MediaReference, MetaValue, Row, Table, TableBody, TableFoot, TableHead,
    Target,
};
use folio_core::resource::{ConversionContext, ResolvedResource};
use quick_xml::events::Event;
use std::collections::BTreeMap;
pub use writer::{JatsProfile, JatsWriter};

const MAX_XML_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<Node>,
}
impl Node {
    fn attr(&self, key: &str) -> &str {
        self.attrs
            .iter()
            .find(|(k, _)| k.rsplit(':').next() == Some(key))
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    }
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|n| n.name == name)
    }
    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |n| n.name == name)
    }
    fn all_text(&self) -> String {
        let mut s = self.text.clone();
        for c in &self.children {
            s.push_str(&c.all_text());
        }
        s
    }
    fn id(&self) -> String {
        self.attr("id").to_owned()
    }
}

pub struct JatsReader;
impl Reader for JatsReader {
    fn supports_extension(&self, name: &str) -> bool {
        matches!(name, "xml" | "jats" | "bits")
    }
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let input = std::str::from_utf8(source).map_err(|error| {
            FormatError::new("jats", format!("XML input is not UTF-8: {error}"))
        })?;
        let normalized = normalize_source(
            input,
            options.tab_stop.unwrap_or(4),
            options.preserve_tabs,
            "jats",
            MAX_XML_BYTES,
        )
        .map_err(|message| FormatError::new("jats", message))?;
        let limits = context.validation_limits();
        let mut root = parse(normalized.as_bytes(), limits.max_nodes, limits.max_depth)?;
        let footnotes = root
            .child("back")
            .into_iter()
            .flat_map(|back| back.children_named("fn-group"))
            .flat_map(|group| group.children_named("fn"))
            .filter_map(|note| {
                let id = note.id();
                (!id.is_empty()).then(|| {
                    (
                        id,
                        (
                            note.clone(),
                            note.children.iter().map(node_count).sum::<usize>(),
                        ),
                    )
                })
            })
            .collect::<BTreeMap<_, _>>();
        let mut expanded_nodes = 0;
        resolve_footnote_xrefs(&mut root, &footnotes, limits.max_nodes, &mut expanded_nodes)
            .map_err(|message| FormatError::new("jats", message))?;
        let mut d = Document::empty();
        d.api_version = vec![1, 23, 1, 2];
        let is_book = root.name == "book";
        let front = root.child("front").or_else(|| root.child("book-meta"));
        if let Some(front) = front {
            metadata(front, &mut d.metadata);
        }
        if let Some(body) = root.child("body").or_else(|| root.child("book-body")) {
            d.blocks.extend(body_blocks(body, is_book));
        }
        if let Some(back) = root.child("back") {
            bibliography(back, &mut d);
        }
        if is_book && d.blocks.is_empty() {
            if let Some(body) = root.child("book-body") {
                d.blocks.extend(body_blocks(body, true));
            }
        }
        resolve_graphics(&mut d, context);
        Ok(d)
    }
}

fn node_count(node: &Node) -> usize {
    1 + node.children.iter().map(node_count).sum::<usize>()
}

fn resolve_footnote_xrefs(
    node: &mut Node,
    footnotes: &BTreeMap<String, (Node, usize)>,
    max_expanded_nodes: usize,
    expanded_nodes: &mut usize,
) -> Result<(), String> {
    for child in &mut node.children {
        if child.name == "xref" && child.attr("ref-type") == "fn" {
            if let Some((note, note_nodes)) = child
                .attr("rid")
                .split_whitespace()
                .next()
                .and_then(|id| footnotes.get(id))
            {
                if *note_nodes > max_expanded_nodes.saturating_sub(*expanded_nodes) {
                    return Err(format!(
                        "JATS footnote expansion exceeds the {max_expanded_nodes} node limit"
                    ));
                }
                *expanded_nodes += note_nodes;
                child.children = vec![Node {
                    name: "jats-note".into(),
                    children: note.children.clone(),
                    ..Node::default()
                }];
                continue;
            }
        }
        resolve_footnote_xrefs(child, footnotes, max_expanded_nodes, expanded_nodes)?;
    }
    Ok(())
}

fn resolve_graphics(document: &mut Document, context: &mut ConversionContext) {
    let mut references = Vec::<(MediaAsset, String)>::new();
    resolve_graphic_blocks(&mut document.blocks, context, &mut references);
    for value in document.metadata.values_mut() {
        resolve_graphic_meta(value, context, &mut references);
    }
    for (asset, logical_path) in references {
        let digest = asset.digest;
        if document.media.insert(asset).is_ok() {
            document.media_references.push(MediaReference {
                logical_path,
                digest,
            });
        }
    }
}

fn resolve_graphic_meta(
    value: &mut MetaValue,
    context: &mut ConversionContext,
    references: &mut Vec<(MediaAsset, String)>,
) {
    match value {
        MetaValue::Map(values) => {
            for value in values.values_mut() {
                resolve_graphic_meta(value, context, references);
            }
        }
        MetaValue::List(values) => {
            for value in values {
                resolve_graphic_meta(value, context, references);
            }
        }
        MetaValue::Inlines(inlines) => resolve_graphic_inlines(inlines, context, references),
        MetaValue::Blocks(blocks) => resolve_graphic_blocks(blocks, context, references),
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
}

fn resolve_graphic_blocks(
    blocks: &mut [Block],
    context: &mut ConversionContext,
    references: &mut Vec<(MediaAsset, String)>,
) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                resolve_graphic_inlines(inlines, context, references);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    resolve_graphic_inlines(line, context, references);
                }
            }
            Block::BlockQuote(inner) | Block::Div(_, inner) => {
                resolve_graphic_blocks(inner, context, references);
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    resolve_graphic_blocks(item, context, references);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    resolve_graphic_inlines(term, context, references);
                    for definition in definitions {
                        resolve_graphic_blocks(definition, context, references);
                    }
                }
            }
            Block::Table(table) => {
                if let Some(short) = &mut table.caption.short {
                    resolve_graphic_inlines(short, context, references);
                }
                resolve_graphic_blocks(&mut table.caption.long, context, references);
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        resolve_graphic_blocks(&mut cell.blocks, context, references);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                if let Some(short) = &mut caption.short {
                    resolve_graphic_inlines(short, context, references);
                }
                resolve_graphic_blocks(&mut caption.long, context, references);
                resolve_graphic_blocks(content, context, references);
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
}

fn resolve_graphic_inlines(
    inlines: &mut [Inline],
    context: &mut ConversionContext,
    references: &mut Vec<(MediaAsset, String)>,
) {
    for inline in inlines {
        match inline {
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _) => {
                resolve_graphic_inlines(children, context, references);
            }
            Inline::Image(_, children, target) => {
                resolve_graphic_inlines(children, context, references);
                if let Ok(ResolvedResource::Embedded { asset, .. }) = context.resolve(&target.url)
                    && let Some(logical_path) = asset.logical_paths.first().cloned()
                {
                    references.push((asset, logical_path));
                }
            }
            Inline::Cite(citations, children) => {
                resolve_graphic_inlines(children, context, references);
                for citation in citations {
                    resolve_graphic_inlines(&mut citation.prefix, context, references);
                    resolve_graphic_inlines(&mut citation.suffix, context, references);
                }
            }
            Inline::Note(blocks) => resolve_graphic_blocks(blocks, context, references),
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
}

/// Parses bounded XML without loading DTDs. Predefined and numeric references
/// are supported; named DTD entities fail as unresolved rather than being
/// fetched or expanded. Pandoc 3.14 resolves local DTD entities, so this is a
/// documented compatibility limitation that avoids unsafe/unbounded expansion.
fn parse(source: &[u8], max_nodes: usize, max_depth: usize) -> Result<Node, FormatError> {
    if source.len() > MAX_XML_BYTES {
        return Err(FormatError::new("jats", "XML input exceeds 32 MiB limit"));
    }
    let mut reader = quick_xml::Reader::from_reader(source);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Node> = Vec::new();
    let mut root = None;
    let mut node_count = 0usize;
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                check_node(&mut node_count, stack.len() + 1, max_nodes, max_depth)?;
                let name = local(&String::from_utf8_lossy(e.name().as_ref()));
                let mut n = Node {
                    name,
                    ..Node::default()
                };
                for a in e.attributes().with_checks(false) {
                    let a = a.map_err(|e| FormatError::new("jats", e.to_string()))?;
                    let k = local(&String::from_utf8_lossy(a.key.as_ref()));
                    let v = a
                        .decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )
                        .map_err(|e| FormatError::new("jats", e.to_string()))?
                        .into_owned();
                    n.attrs.push((k, v));
                }
                stack.push(n);
            }
            Ok(Event::Empty(e)) => {
                check_node(&mut node_count, stack.len() + 1, max_nodes, max_depth)?;
                let name = local(&String::from_utf8_lossy(e.name().as_ref()));
                let mut n = Node {
                    name,
                    ..Node::default()
                };
                for a in e.attributes().with_checks(false) {
                    let a = a.map_err(|e| FormatError::new("jats", e.to_string()))?;
                    n.attrs.push((
                        local(&String::from_utf8_lossy(a.key.as_ref())),
                        a.decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )
                        .map_err(|e| FormatError::new("jats", e.to_string()))?
                        .into_owned(),
                    ));
                }
                push_node(n, &mut stack, &mut root);
            }
            Ok(Event::Text(e)) => {
                if !stack.is_empty() {
                    check_node(&mut node_count, stack.len(), max_nodes, max_depth)?;
                }
                if let Some(n) = stack.last_mut() {
                    n.children.push(Node {
                        text: e
                            .decode()
                            .map_err(|e| FormatError::new("jats", e.to_string()))?
                            .into_owned(),
                        ..Node::default()
                    });
                }
            }
            Ok(Event::CData(e)) => {
                if !stack.is_empty() {
                    check_node(&mut node_count, stack.len(), max_nodes, max_depth)?;
                }
                if let Some(n) = stack.last_mut() {
                    n.children.push(Node {
                        text: String::from_utf8_lossy(&e).into_owned(),
                        ..Node::default()
                    });
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if !stack.is_empty() {
                    check_node(&mut node_count, stack.len(), max_nodes, max_depth)?;
                }
                let raw = e
                    .decode()
                    .map_err(|e| FormatError::new("jats", e.to_string()))?;
                let decoded = if let Some(ch) = e
                    .resolve_char_ref()
                    .map_err(|e| FormatError::new("jats", e.to_string()))?
                {
                    ch.to_string()
                } else {
                    quick_xml::escape::unescape(&format!("&{raw};"))
                        .map_err(|e| FormatError::new("jats", e.to_string()))?
                        .into_owned()
                };
                if let Some(n) = stack.last_mut() {
                    n.children.push(Node {
                        text: decoded,
                        ..Node::default()
                    });
                }
            }
            Ok(Event::End(_)) => {
                if let Some(n) = stack.pop() {
                    push_node(n, &mut stack, &mut root)
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(FormatError::new("jats", format!("malformed XML: {e}"))),
            _ => {}
        }
        buf.clear();
    }
    root.ok_or_else(|| FormatError::new("jats", "empty or truncated XML document"))
}
fn check_node(
    count: &mut usize,
    depth: usize,
    max_nodes: usize,
    max_depth: usize,
) -> Result<(), FormatError> {
    *count = count
        .checked_add(1)
        .ok_or_else(|| FormatError::new("jats", "XML node count overflow"))?;
    if *count > max_nodes {
        return Err(FormatError::new(
            "jats",
            format!("XML node limit {max_nodes} exceeded"),
        ));
    }
    if depth > max_depth {
        return Err(FormatError::new(
            "jats",
            format!("XML depth limit {max_depth} exceeded"),
        ));
    }
    Ok(())
}
fn push_node(n: Node, stack: &mut [Node], root: &mut Option<Node>) {
    if let Some(p) = stack.last_mut() {
        p.children.push(n)
    } else if root.is_none() {
        *root = Some(n)
    }
}
fn local(s: &str) -> String {
    s.rsplit(':').next().unwrap_or(s).to_owned()
}

fn metadata(front: &Node, meta: &mut BTreeMap<String, MetaValue>) {
    let title = front
        .child("article-meta")
        .or_else(|| front.child("book-meta"))
        .and_then(|x| x.child("title-group"))
        .and_then(|x| x.child("article-title").or_else(|| x.child("book-title")))
        .or_else(|| {
            front
                .child("title-group")
                .and_then(|x| x.child("book-title"))
        })
        .or_else(|| {
            front
                .child("book-title-group")
                .and_then(|x| x.child("book-title"))
        });
    if let Some(t) = title {
        meta.insert("title".into(), MetaValue::Inlines(inlines(t)));
    }
    let container = front
        .child("article-meta")
        .or_else(|| front.child("book-meta"))
        .unwrap_or(front);
    let authors: Vec<_> = container
        .children
        .iter()
        .filter(|n| n.name == "contrib-group")
        .flat_map(|g| g.children_named("contrib"))
        .filter(|c| c.attr("contrib-type") == "author" || c.attr("contrib-type").is_empty())
        .filter_map(|c| c.child("name").map(author_name))
        .map(MetaValue::Inlines)
        .collect();
    if !authors.is_empty() {
        meta.insert("author".into(), MetaValue::List(authors));
    }
    if let Some(abs) = container.child("abstract") {
        let b = body_blocks(abs, false);
        meta.insert("abstract".into(), MetaValue::Blocks(b));
    }
}
fn author_name(name: &Node) -> Vec<Inline> {
    let components: Vec<_> = ["prefix", "given-names", "surname", "suffix"]
        .iter()
        .filter_map(|part| name.child(part))
        .collect();
    let mut result = Vec::new();
    for (index, component) in components.iter().enumerate() {
        if index > 0 {
            result.push(Inline::Space);
        }
        result.extend(inlines(component));
    }
    result
}
fn attr(n: &Node) -> Attr {
    Attr {
        identifier: n.id(),
        classes: Vec::new(),
        key_values: Vec::new(),
    }
}
fn body_blocks(n: &Node, book: bool) -> Vec<Block> {
    let mut out = Vec::new();
    for c in &n.children {
        match c.name.as_str() {
            "sec" | "book-part" => {
                let title = c.child("title").or_else(|| {
                    c.child("book-part-meta")
                        .and_then(|m| m.child("title-group"))
                        .and_then(|t| t.child("title"))
                });
                let level = if book { 2 } else { 1 };
                if let Some(t) = title {
                    out.push(Block::Header(level, attr(c), inlines(t)));
                }
                out.extend(body_blocks(c, book));
            }
            "p" => {
                let xs = inlines(c);
                if !xs.is_empty() {
                    out.push(Block::Para(xs));
                }
            }
            "preformat" => out.push(Block::CodeBlock(attr(c), c.all_text())),
            "fig" => {
                let caption = c
                    .child("caption")
                    .map(|x| body_blocks(x, false))
                    .unwrap_or_default();
                let content = c
                    .children
                    .iter()
                    .filter(|x| x.name == "graphic" || x.name == "media")
                    .map(|x| {
                        Block::Para(vec![Inline::Image(
                            Attr::empty(),
                            Vec::new(),
                            Target {
                                url: x.attr("href").to_owned(),
                                title: String::new(),
                            },
                        )])
                    })
                    .collect();
                out.push(Block::Figure(
                    attr(c),
                    folio_core::model::Caption {
                        short: None,
                        long: caption,
                    },
                    content,
                ));
            }
            "table-wrap" => {
                if let Some(table) = c.child("table") {
                    out.push(Block::Table(Box::new(table_model(c, table))));
                } else if let Some(caption) = c.child("caption") {
                    out.extend(body_blocks(caption, false));
                }
            }
            "disp-formula" | "inline-formula" => {
                let math = c.all_text();
                let m = Inline::Math(
                    if c.name == "disp-formula" {
                        MathType::DisplayMath
                    } else {
                        MathType::InlineMath
                    },
                    math,
                );
                out.push(Block::Para(vec![m]));
            }
            "list" => {
                let items: Vec<Vec<Block>> = c
                    .children_named("list-item")
                    .map(|x| body_blocks(x, false))
                    .collect();
                if c.attr("list-type") == "order" {
                    out.push(Block::OrderedList(
                        folio_core::model::ListAttributes {
                            start: 1,
                            style: folio_core::model::ListNumberStyle::DefaultStyle,
                            delimiter: folio_core::model::ListNumberDelimiter::DefaultDelim,
                        },
                        items,
                    ))
                } else {
                    out.push(Block::BulletList(items))
                }
            }
            "title" | "label" | "caption" | "graphic" | "table" | "table-wrap-foot"
            | "fn-group" | "ref-list" | "book-part-meta" => {}
            _ => out.extend(body_blocks(c, book)),
        }
    }
    out
}
fn table_model(wrapper: &Node, table: &Node) -> Table {
    let rows: Vec<Row> = table
        .children
        .iter()
        .flat_map(|group| {
            if group.name == "tr" {
                vec![group]
            } else {
                group
                    .children
                    .iter()
                    .filter(|row| row.name == "tr")
                    .collect()
            }
        })
        .map(|row| Row {
            attr: attr(row),
            cells: row
                .children
                .iter()
                .filter(|cell| cell.name == "td" || cell.name == "th")
                .map(|cell| Cell {
                    attr: attr(cell),
                    alignment: Alignment::Default,
                    row_span: 1,
                    column_span: 1,
                    blocks: vec![Block::Plain(inlines(cell))],
                })
                .collect(),
        })
        .collect();
    let columns = rows.first().map(|row| row.cells.len()).unwrap_or(0);
    let caption = wrapper
        .child("caption")
        .map(|c| Caption {
            short: None,
            long: body_blocks(c, false),
        })
        .unwrap_or(Caption {
            short: None,
            long: Vec::new(),
        });
    Table {
        attr: attr(wrapper),
        caption,
        columns: (0..columns)
            .map(|_| ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            })
            .collect(),
        head: TableHead {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: rows,
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    }
}

fn inlines(n: &Node) -> Vec<Inline> {
    let mut out = Vec::new();
    if !n.text.is_empty() {
        push_text(&n.text, &mut out);
    }
    for c in &n.children {
        if c.name.is_empty() {
            push_text(&c.text, &mut out);
            continue;
        }
        let x = inlines(c);
        match c.name.as_str() {
            "italic" | "i" => out.push(Inline::Emph(x)),
            "bold" | "b" => out.push(Inline::Strong(x)),
            "underline" => out.push(Inline::Underline(x)),
            "sup" => out.push(Inline::Superscript(x)),
            "sub" => out.push(Inline::Subscript(x)),
            "monospace" | "code" => out.push(Inline::Code(attr(c), c.all_text())),
            "xref" => {
                if let Some(note) = c.child("jats-note") {
                    out.push(Inline::Note(body_blocks(note, false)));
                    continue;
                }
                let ids: Vec<_> = c.attr("rid").split_whitespace().collect();
                if c.attr("ref-type") == "bibr" {
                    out.push(Inline::Cite(
                        ids.iter()
                            .map(|id| Citation {
                                id: (*id).into(),
                                mode: CitationMode::NormalCitation,
                                prefix: vec![],
                                suffix: vec![],
                                note_number: 0,
                                hash: 0,
                            })
                            .collect(),
                        x,
                    ));
                } else {
                    out.push(Inline::Link(
                        Attr {
                            key_values: vec![("ref-type".into(), c.attr("ref-type").into())],
                            ..Attr::empty()
                        },
                        x,
                        Target {
                            url: ids.first().map(|id| format!("#{id}")).unwrap_or_default(),
                            title: String::new(),
                        },
                    ));
                }
            }
            "inline-graphic" | "graphic" => out.push(Inline::Image(
                Attr::empty(),
                Vec::new(),
                Target {
                    url: c.attr("href").into(),
                    title: String::new(),
                },
            )),
            "break" => out.push(Inline::LineBreak),
            "named-content" | "styled-content" => out.push(Inline::Span(attr(c), x)),
            "textual-formula" => out.push(Inline::Math(MathType::InlineMath, c.all_text())),
            _ => out.extend(x),
        }
    }
    if matches!(out.last(), Some(Inline::Space)) {
        out.pop();
    }
    out
}
fn push_text(s: &str, out: &mut Vec<Inline>) {
    let mut word = String::new();
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !word.is_empty() {
                out.push(Inline::Str(std::mem::take(&mut word)));
            }
            if !out.is_empty() && !matches!(out.last(), Some(Inline::Space)) {
                out.push(Inline::Space);
            }
        } else {
            word.push(ch);
        }
    }
    if !word.is_empty() {
        out.push(Inline::Str(word));
    }
}
/// Pandoc's JATS reader currently retains reference IDs in metadata but drops
/// mixed-citation content; match that narrow compatibility boundary.
fn bibliography(back: &Node, d: &mut Document) {
    let refs: Vec<_> = back
        .children
        .iter()
        .flat_map(|n| {
            if n.name == "ref-list" {
                n.children
                    .iter()
                    .filter(|x| x.name == "ref")
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            }
        })
        .map(|r| {
            let mut m = BTreeMap::new();
            m.insert("id".into(), MetaValue::String(r.id()));
            MetaValue::Map(m)
        })
        .collect();
    if !refs.is_empty() {
        d.metadata
            .insert("references".into(), MetaValue::List(refs));
        d.blocks.push(Block::Div(
            Attr {
                identifier: "refs".into(),
                ..Attr::empty()
            },
            Vec::new(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Reader;
    use folio_core::resource::ConversionContext;
    fn context() -> ConversionContext {
        ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: std::env::current_dir().unwrap(),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: Default::default(),
            source: None,
        })
        .unwrap()
    }
    fn read(s: &str) -> Document {
        read_with_options(s, &FormatOptions::default()).unwrap()
    }
    fn read_with_options(s: &str, options: &FormatOptions) -> Result<Document, FormatError> {
        JatsReader.read(s.as_bytes(), options, &mut context())
    }

    #[test]
    fn tab_options_match_pandoc_314_and_bound_normalization() {
        let source = include_str!("../../tests/compat/jats/reader/tab-options.xml");
        let options_and_snapshots = [
            (FormatOptions::default(), "default"),
            (
                FormatOptions {
                    tab_stop: Some(2),
                    ..FormatOptions::default()
                },
                "stop-2",
            ),
            (
                FormatOptions {
                    tab_stop: Some(8),
                    ..FormatOptions::default()
                },
                "stop-8",
            ),
            (
                FormatOptions {
                    preserve_tabs: true,
                    ..FormatOptions::default()
                },
                "preserve",
            ),
            (
                FormatOptions {
                    tab_stop: Some(8),
                    preserve_tabs: false,
                    ..FormatOptions::default()
                },
                "preserve-false-stop-8",
            ),
        ];
        let snapshot_dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/compat/jats/reader");
        for (options, name) in options_and_snapshots {
            let document = read_with_options(source, &options).unwrap();
            let actual: serde_json::Value =
                serde_json::from_slice(&crate::json::encode(&document).unwrap()).unwrap();
            let expected: serde_json::Value = serde_json::from_slice(
                &std::fs::read(snapshot_dir.join(format!("tab-options.{name}.expected.json")))
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(actual, expected, "{name}");
        }
        let source = format!("\u{feff}{}", source.replace('\n', "\r\n"));
        let document = read_with_options(&source, &FormatOptions::default()).unwrap();
        let actual: serde_json::Value =
            serde_json::from_slice(&crate::json::encode(&document).unwrap()).unwrap();
        let expected: serde_json::Value = serde_json::from_slice(
            &std::fs::read(snapshot_dir.join("tab-options.default.expected.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(actual, expected);
        for tab_stop in [Some(0), Some(usize::MAX)] {
            assert!(
                read_with_options(
                    "<article><body><preformat>\ta</preformat></body></article>",
                    &FormatOptions {
                        tab_stop,
                        ..FormatOptions::default()
                    }
                )
                .is_err()
            );
        }
    }
    fn read_with_limits(
        s: &str,
        max_nodes: usize,
        max_depth: usize,
    ) -> Result<Document, FormatError> {
        let mut options = folio_core::resource::ResourceOptions {
            input_base: std::env::current_dir().unwrap(),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: Default::default(),
            source: None,
        };
        options.quotas.max_nodes = max_nodes;
        options.quotas.max_depth = max_depth;
        JatsReader.read(
            s.as_bytes(),
            &FormatOptions::default(),
            &mut ConversionContext::new(options).unwrap(),
        )
    }
    #[test]
    fn article_front_body_back_metadata_and_refs() {
        let d = read(
            "<article><front><article-meta><title-group><article-title>Paper</article-title></title-group><contrib-group><contrib contrib-type='author'><name><given-names>Ada</given-names><surname>Lovelace</surname></name></contrib></contrib-group><abstract><p>Summary</p></abstract></article-meta></front><body><sec id='s'><title>Intro</title><p>Text <xref ref-type='bibr' rid='r1'>one</xref>.</p></sec></body><back><ref-list><ref id='r1'><mixed-citation>Reference</mixed-citation></ref></ref-list></back></article>",
        );
        assert!(d.metadata.contains_key("title"));
        assert!(d.metadata.contains_key("author"));
        assert!(d.metadata.contains_key("abstract"));
        assert!(d.metadata.contains_key("references"));
        assert!(
            matches!(&d.blocks[1],Block::Para(xs) if xs.iter().any(|x|matches!(x,Inline::Cite(_, _))))
        );
    }
    #[test]
    fn footnote_xref_becomes_an_inline_note() {
        let d = read(
            "<article><body><p>Text<xref ref-type='fn' rid='fn1'>1</xref></p></body><back><fn-group><fn id='fn1'><p>Note text.</p></fn></fn-group></back></article>",
        );
        assert!(matches!(
            &d.blocks[0],
            Block::Para(xs) if matches!(&xs[1], Inline::Note(note) if note == &vec![Block::Para(vec![Inline::Str("Note".into()), Inline::Space, Inline::Str("text.".into())])])
        ));
    }

    #[test]
    fn footnote_xref_expansion_obeys_node_budget() {
        let references = "<xref ref-type='fn' rid='fn1'/>".repeat(8);
        let source = format!(
            "<article><body><p>{references}</p></body><back><fn-group><fn id='fn1'><p><italic><bold><sub>Note</sub></bold></italic></p></fn></fn-group></back></article>"
        );
        let error = read_with_limits(&source, 19, 32).unwrap_err();
        assert_eq!(error.format, "jats");
        assert!(
            error
                .message
                .contains("footnote expansion exceeds the 19 node limit"),
            "unexpected error: {}",
            error.message
        );
    }

    #[test]
    fn bits_book_sections_and_empty_article() {
        let d = read(
            "<book><book-meta><book-title-group><book-title>Book</book-title></book-title-group></book-meta><book-body><book-part><book-part-meta><title-group><title>Part</title></title-group></book-part-meta><body><sec><title>Chapter</title><p>Words</p></sec></body></book-part></book-body></book>",
        );
        assert!(d.blocks.iter().any(|b| matches!(b, Block::Header(2, _, _))));
        assert!(
            matches!(&d.metadata["title"], MetaValue::Inlines(xs) if xs.iter().any(|inline| matches!(inline, Inline::Str(text) if text == "Book")))
        );
        assert!(
            read("<article><front/><body/><back/></article>")
                .blocks
                .is_empty()
        );
    }
    #[test]
    fn figure_and_xref_preserve_ids() {
        let d = read(
            "<article><body><p><xref ref-type='fig' rid='f1'>Figure</xref></p><fig id='f1'><caption><p>Caption</p></caption><graphic xlink:href='f.png'/></fig></body></article>",
        );
        assert!(
            matches!(&d.blocks[0],Block::Para(xs) if matches!(&xs[0],Inline::Link(_,_,t) if t.url=="#f1"))
        );
        assert!(matches!(&d.blocks[1],Block::Figure(a,_,_) if a.identifier=="f1"));
    }
    #[test]
    fn independent_fixture_covers_reader_features() {
        let d = read(include_str!("fixtures/article.xml"));
        assert!(d.metadata.contains_key("author"));
        assert!(d.metadata.contains_key("abstract"));
        assert!(
            d.blocks
                .iter()
                .any(|b| matches!(b, Block::Figure(a, _, _) if a.identifier == "fixture-figure"))
        );
        assert!(d.blocks.iter().any(
            |b| matches!(b, Block::Para(xs) if xs.iter().any(|x| matches!(x, Inline::Cite(_, _))))
        ));
        let paragraph = d
            .blocks
            .iter()
            .find_map(|b| {
                if let Block::Para(xs) = b {
                    Some(xs)
                } else {
                    None
                }
            })
            .unwrap();
        let emphasis = paragraph
            .iter()
            .position(|x| matches!(x, Inline::Emph(_)))
            .unwrap();
        let figure_link = paragraph
            .iter()
            .position(
                |x| matches!(x, Inline::Link(_, _, target) if target.url == "#fixture-figure"),
            )
            .unwrap();
        assert!(emphasis < figure_link);
        assert!(matches!(paragraph.get(emphasis + 1), Some(Inline::Space)));
    }

    #[test]
    fn table_and_formula_are_modeled() {
        let d = read(
            "<article><body><table-wrap id='t'><caption><p>Rows</p></caption><table><tbody><tr><td>A</td><td>B</td></tr></tbody></table></table-wrap><disp-formula><tex-math>x</tex-math></disp-formula></body></article>",
        );
        assert!(
            matches!(&d.blocks[0], Block::Table(t) if t.bodies[0].body_rows[0].cells.len() == 2)
        );
        assert!(
            matches!(&d.blocks[1], Block::Para(xs) if matches!(&xs[0], Inline::Math(MathType::DisplayMath, _)))
        );
    }

    #[test]
    fn decodes_xml_references_and_separates_author_name_parts() {
        let d = read(
            "<article><front><article-meta><contrib-group><contrib><name><given-names>Ada</given-names><surname>Lovelace</surname></name></contrib></contrib-group></article-meta></front><body><p>A &amp; B &#x1F600; &#65;</p></body></article>",
        );
        assert!(
            matches!(&d.metadata["author"], MetaValue::List(authors) if matches!(&authors[0], MetaValue::Inlines(xs) if xs == &vec![Inline::Str("Ada".into()), Inline::Space, Inline::Str("Lovelace".into())]))
        );
        assert!(
            matches!(&d.blocks[0], Block::Para(xs) if xs.iter().any(|x| matches!(x, Inline::Str(s) if s == "&")) && xs.iter().any(|x| matches!(x, Inline::Str(s) if s == "😀")) && xs.iter().any(|x| matches!(x, Inline::Str(s) if s == "A")))
        );
    }

    #[test]
    fn resolves_local_and_data_uri_graphics_without_changing_targets() {
        let data_uri = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==";
        let source = format!(
            "<article><body><fig><graphic xlink:href='station.gif'/></fig><p><inline-graphic xlink:href='{data_uri}'/></p></body></article>"
        );
        let fixture_dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/compat/jats/reader");
        let fixture_dir = std::fs::canonicalize(fixture_dir).unwrap();
        let mut context = ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: fixture_dir.clone(),
            allowed_roots: vec![fixture_dir],
            search_paths: vec![],
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let d = JatsReader
            .read(source.as_bytes(), &FormatOptions::default(), &mut context)
            .unwrap();
        let Block::Figure(_, _, content) = &d.blocks[0] else {
            panic!("expected figure")
        };
        assert!(
            matches!(&content[0], Block::Para(xs) if matches!(&xs[0], Inline::Image(_, _, target) if target.url == "station.gif"))
        );
        assert!(
            matches!(&d.blocks[1], Block::Para(xs) if matches!(&xs[0], Inline::Image(_, _, target) if target.url == data_uri))
        );
        let digest = folio_core::model::ContentDigest([
            0x1e, 0x85, 0xec, 0x81, 0xb9, 0x80, 0x0b, 0x4c, 0x44, 0x3d, 0x39, 0xca, 0xca, 0x0d,
            0x09, 0x26, 0x08, 0x9a, 0x3a, 0xc2, 0x01, 0x12, 0x0d, 0xb1, 0xce, 0xb4, 0x5b, 0x93,
            0x78, 0x94, 0x80, 0xb8,
        ]);
        assert_eq!(d.media.len(), 1);
        assert_eq!(d.media_references.len(), 2);
        assert!(
            d.media_references
                .iter()
                .all(|reference| reference.digest == digest)
        );
        let asset = d.media.get(&digest).unwrap();
        assert_eq!(asset.bytes.len(), 34);
        assert!(asset.logical_paths.contains(&"station.gif".to_owned()));
        assert_eq!(context.resource_count(), 1);
        assert_eq!(context.total_bytes(), 34);
    }

    #[test]
    fn missing_denied_and_remote_graphics_do_not_break_the_document() {
        let source = "<article><body><p><inline-graphic xlink:href='missing.gif'/><inline-graphic xlink:href='station.gif'/><inline-graphic xlink:href='https://example.test/x.gif'/></p></body></article>";
        let fixture_dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/compat/jats/reader");
        let mut context = ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: std::fs::canonicalize(fixture_dir).unwrap(),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let d = JatsReader
            .read(source.as_bytes(), &FormatOptions::default(), &mut context)
            .unwrap();
        assert!(
            matches!(&d.blocks[0], Block::Para(xs) if matches!(&xs[0], Inline::Image(_, _, target) if target.url == "missing.gif") && matches!(&xs[1], Inline::Image(_, _, target) if target.url == "station.gif") && matches!(&xs[2], Inline::Image(_, _, target) if target.url == "https://example.test/x.gif"))
        );
        assert!(d.media.is_empty());
        assert!(d.media_references.is_empty());
    }

    #[test]
    fn enforces_xml_size_depth_and_node_limits_before_conversion() {
        assert!(
            JatsReader
                .read(
                    &vec![b' '; MAX_XML_BYTES + 1],
                    &FormatOptions::default(),
                    &mut context()
                )
                .is_err()
        );
        assert!(read_with_limits("<a><b><c/></b></a>", 100, 2).is_err());
        assert!(read_with_limits("<a><b/><c/></a>", 2, 10).is_err());
    }

    #[test]
    fn unsupported_named_dtd_entities_fail_without_expansion() {
        let xml = "<!DOCTYPE article [<!ENTITY alpha '&#x03B1;'><!ENTITY nested 'A&alpha;B'>]><article><body><p>&nested;</p></body></article>";
        let error = JatsReader
            .read(xml.as_bytes(), &FormatOptions::default(), &mut context())
            .unwrap_err();
        assert_eq!(error.format, "jats");
        assert!(error.message.to_lowercase().contains("entity"));
    }

    #[test]
    fn bibliography_content_matches_pandocs_id_only_boundary() {
        let d = read(
            "<article><back><ref-list><ref id='r1'><mixed-citation>Smith <italic>Title</italic>. 2020</mixed-citation></ref></ref-list></back></article>",
        );
        assert_eq!(
            d.metadata["references"],
            MetaValue::List(vec![MetaValue::Map(BTreeMap::from([(
                "id".into(),
                MetaValue::String("r1".into())
            )]))])
        );
    }

    #[test]
    fn rejects_truncated_xml() {
        assert!(
            JatsReader
                .read(b"<article>", &FormatOptions::default(), &mut context())
                .is_err()
        );
    }
}
