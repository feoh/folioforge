//! Namespace-aware OpenDocument content mapping shared by flat XML and ODT readers.
//!
//! Mapping is intentionally bounded: page layout, fields, drawings other than
//! images, tracked changes, and complex list restart semantics are not modeled.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Reader, Writer};
use folio_core::{
    model::*,
    resource::{ConversionContext, ResolvedResource},
};
use quick_xml::{
    Reader as XmlReader,
    events::{BytesStart, Event},
};
use std::{
    collections::{BTreeMap, HashMap},
    io::Cursor,
};

const OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";
const DRAW: &str = "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0";
const FO: &str = "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0";
const STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";

#[derive(Clone, Debug, Default)]
struct Node {
    ns: String,
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
    text: String,
}
impl Node {
    fn attr(&self, ns: &str, name: &str) -> Option<&str> {
        let prefix = match ns {
            OFFICE => "office",
            TEXT => "text",
            TABLE => "table",
            DRAW => "draw",
            FO => "fo",
            STYLE => "style",
            "urn:oasis:names:tc:opendocument:xmlns:xlink:1.0" => "xlink",
            _ => return None,
        };
        self.attrs
            .iter()
            .find(|(k, _)| k == &format!("{prefix}:{name}"))
            .map(|(_, v)| v.as_str())
    }
    fn child(&self, ns: &str, name: &str) -> Option<&Node> {
        self.children.iter().find(|n| n.ns == ns && n.name == name)
    }
    fn children_named<'a>(
        &'a self,
        ns: &'a str,
        name: &'a str,
    ) -> impl Iterator<Item = &'a Node> + 'a {
        self.children
            .iter()
            .filter(move |n| n.ns == ns && n.name == name)
    }
}
fn local(raw: &[u8]) -> (String, String) {
    let s = String::from_utf8_lossy(raw);
    let mut p = s.splitn(2, ':');
    let a = p.next().unwrap_or("");
    match p.next() {
        Some(b) => (a.into(), b.into()),
        None => (String::new(), a.into()),
    }
}
fn parse_attrs(
    e: &BytesStart<'_>,
    decoder: quick_xml::encoding::Decoder,
    namespaces: &mut HashMap<String, String>,
) -> Result<Vec<(String, String)>, String> {
    let mut raw = Vec::new();
    for a in e.attributes() {
        let a = a.map_err(|x| x.to_string())?;
        let (p, k) = local(a.key.as_ref());
        let v = a
            .decoded_and_normalized_value(quick_xml::XmlVersion::Implicit1_0, decoder)
            .map_err(|x| x.to_string())?
            .into_owned();
        raw.push((p, k, v));
    }
    for (prefix, key, value) in &raw {
        if prefix == "xmlns" {
            namespaces.insert(key.clone(), value.clone());
        } else if prefix.is_empty() && key == "xmlns" {
            namespaces.insert(String::new(), value.clone());
        }
    }
    let attrs = raw
        .into_iter()
        .map(|(prefix, name, value)| {
            if prefix.is_empty() || prefix == "xmlns" {
                return (
                    if prefix == "xmlns" {
                        format!("xmlns:{name}")
                    } else {
                        name
                    },
                    value,
                );
            }
            let uri = namespaces.get(&prefix).map(String::as_str).unwrap_or("");
            let canonical = canonical_prefix(uri).unwrap_or(prefix.as_str());
            (format!("{canonical}:{name}"), value)
        })
        .collect();
    Ok(attrs)
}
fn canonical_prefix(uri: &str) -> Option<&'static str> {
    match uri {
        OFFICE => Some("office"),
        TEXT => Some("text"),
        TABLE => Some("table"),
        DRAW => Some("draw"),
        FO => Some("fo"),
        STYLE => Some("style"),
        "urn:oasis:names:tc:opendocument:xmlns:xlink:1.0" => Some("xlink"),
        _ => None,
    }
}
fn namespace_for(prefix: &str, namespaces: &HashMap<String, String>) -> String {
    namespaces
        .get(prefix)
        .and_then(|uri| canonical_prefix(uri))
        .map(str::to_owned)
        .map(|p| {
            match p.as_str() {
                "office" => OFFICE,
                "text" => TEXT,
                "table" => TABLE,
                "draw" => DRAW,
                "fo" => FO,
                "style" => STYLE,
                _ => "",
            }
            .into()
        })
        .unwrap_or_default()
}
fn parse(xml: &[u8]) -> Result<Node, String> {
    if xml.len() > 32 * 1024 * 1024 {
        return Err("OpenDocument XML exceeds 32 MiB".into());
    }
    let mut r = XmlReader::from_reader(xml);
    r.config_mut().trim_text(false);
    let mut stack = vec![Node::default()];
    let mut namespaces = HashMap::new();
    let mut nodes = 0usize;
    loop {
        match r.read_event().map_err(|e| e.to_string())? {
            Event::Start(e) => {
                nodes = nodes
                    .checked_add(1)
                    .ok_or("OpenDocument XML node count overflow")?;
                if nodes > 1_000_000 {
                    return Err("OpenDocument XML node limit exceeded".into());
                }
                if stack.len() >= 512 {
                    return Err("OpenDocument XML nesting exceeds 512 elements".into());
                }
                let attrs = parse_attrs(&e, r.decoder(), &mut namespaces)?;
                let (prefix, name) = local(e.name().as_ref());
                let ns = namespace_for(&prefix, &namespaces);
                stack.push(Node {
                    ns,
                    name,
                    attrs,
                    ..Node::default()
                });
            }
            Event::Empty(e) => {
                nodes = nodes
                    .checked_add(1)
                    .ok_or("OpenDocument XML node count overflow")?;
                if nodes > 1_000_000 {
                    return Err("OpenDocument XML node limit exceeded".into());
                }
                let attrs = parse_attrs(&e, r.decoder(), &mut namespaces)?;
                let (prefix, name) = local(e.name().as_ref());
                let ns = namespace_for(&prefix, &namespaces);
                stack.last_mut().unwrap().children.push(Node {
                    ns,
                    name,
                    attrs,
                    ..Node::default()
                });
            }
            Event::End(_) => {
                if stack.len() < 2 {
                    return Err("unexpected closing tag".into());
                }
                let n = stack.pop().unwrap();
                stack.last_mut().unwrap().children.push(n)
            }
            Event::Text(t) => {
                let s = t.decode().map_err(|e| e.to_string())?;
                stack.last_mut().unwrap().text.push_str(&s)
            }
            Event::CData(t) => stack
                .last_mut()
                .unwrap()
                .text
                .push_str(&t.decode().map_err(|e| e.to_string())?),
            Event::DocType(_) => return Err("DOCTYPE is not allowed".into()),
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 {
        return Err("unclosed XML element".into());
    }
    let mut fragment = stack.remove(0);
    if fragment.children.len() != 1 {
        return Err("XML must contain exactly one document root".into());
    }
    Ok(fragment.children.remove(0))
}
fn fail(s: impl Into<String>) -> FormatError {
    FormatError::new("opendocument", s)
}
#[derive(Clone, Default)]
struct Style {
    parent: Option<String>,
    props: BTreeMap<String, String>,
}
#[derive(Clone, Copy)]
struct ListStyle {
    style: ListNumberStyle,
    delimiter: ListNumberDelimiter,
}
fn collect_styles(root: &Node) -> (HashMap<String, Style>, HashMap<String, ListStyle>) {
    let mut out = HashMap::new();
    let mut lists = HashMap::new();
    fn walk(n: &Node, out: &mut HashMap<String, Style>, lists: &mut HashMap<String, ListStyle>) {
        if n.ns == OFFICE && (n.name == "automatic-styles" || n.name == "styles") {
            for list in n.children_named(TEXT, "list-style") {
                let Some(name) = list.attr(STYLE, "name") else {
                    continue;
                };
                if let Some(level) = list
                    .children
                    .iter()
                    .find(|child| child.ns == TEXT && child.name == "list-level-style-number")
                {
                    let number_style = match level.attr(STYLE, "num-format") {
                        Some("a") => ListNumberStyle::LowerAlpha,
                        Some("A") => ListNumberStyle::UpperAlpha,
                        Some("i") => ListNumberStyle::LowerRoman,
                        Some("I") => ListNumberStyle::UpperRoman,
                        _ => ListNumberStyle::Decimal,
                    };
                    let delimiter = match level.attr(STYLE, "num-suffix") {
                        Some(")") => ListNumberDelimiter::OneParen,
                        Some("") => ListNumberDelimiter::DefaultDelim,
                        _ => ListNumberDelimiter::Period,
                    };
                    lists.insert(
                        name.to_owned(),
                        ListStyle {
                            style: number_style,
                            delimiter,
                        },
                    );
                }
            }
            for s in n.children_named(STYLE, "style") {
                let name = s.attr(STYLE, "name").unwrap_or("").to_owned();
                let parent = s.attr(STYLE, "parent-style-name").map(str::to_owned);
                let mut props = BTreeMap::new();
                for p in &s.children {
                    for (k, v) in &p.attrs {
                        if let Some(property) = k.strip_prefix("fo:") {
                            props.insert(property.into(), v.clone());
                        }
                    }
                }
                out.insert(name, Style { parent, props });
            }
        }
        for c in &n.children {
            walk(c, out, lists)
        }
    }
    walk(root, &mut out, &mut lists);
    (out, lists)
}
fn resolve_style(name: &str, styles: &HashMap<String, Style>) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    let mut chain = Vec::new();
    let mut current = Some(name.to_owned());
    while let Some(n) = current {
        if chain.contains(&n) {
            break;
        }
        chain.push(n.clone());
        current = styles.get(&n).and_then(|s| s.parent.clone());
    }
    for n in chain.iter().rev() {
        if let Some(s) = styles.get(n) {
            result.extend(s.props.clone())
        }
    }
    result
}
fn attr_for_style(name: Option<&str>, styles: &HashMap<String, Style>) -> Attr {
    let mut a = Attr::empty();
    if let Some(name) = name {
        a.classes.push(name.into());
        let p = resolve_style(name, styles);
        if p.get("font-weight").is_some_and(|v| v == "bold") {
            a.classes.push("odf-bold".into())
        }
        if p.get("font-style").is_some_and(|v| v == "italic") {
            a.classes.push("odf-italic".into())
        }
        if let Some(v) = p.get("text-underline-style") {
            if v != "none" {
                a.classes.push("odf-underline".into())
            }
        }
    }
    a
}
fn inlines(
    n: &Node,
    styles: &HashMap<String, Style>,
    list_styles: &HashMap<String, ListStyle>,
) -> Vec<Inline> {
    let mut out = Vec::new();
    if !n.text.is_empty() {
        out.push(Inline::Str(n.text.clone()))
    }
    for c in &n.children {
        match (c.ns.as_str(), c.name.as_str()) {
            (TEXT, "s") => out.push(Inline::Str(
                " ".repeat(
                    c.attr(TEXT, "c")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(1)
                        .clamp(1, 1000),
                ),
            )),
            (TEXT, "tab") => out.push(Inline::Str("\t".into())),
            (TEXT, "line-break") => out.push(Inline::LineBreak),
            (TEXT, "span") => {
                let mut a = attr_for_style(c.attr(TEXT, "style-name"), styles);
                let nested = inlines(c, styles, list_styles);
                if a.classes.iter().any(|x| x == "odf-bold") {
                    out.push(Inline::Strong(nested))
                } else if a.classes.iter().any(|x| x == "odf-italic") {
                    out.push(Inline::Emph(nested))
                } else {
                    a.classes.retain(|x| !x.starts_with("odf-"));
                    out.push(Inline::Span(a, nested))
                }
            }
            (TEXT, "a") => {
                let u = c.attr(TEXT, "href").unwrap_or("").to_owned();
                out.push(Inline::Link(
                    Attr::empty(),
                    inlines(c, styles, list_styles),
                    Target {
                        url: u,
                        title: String::new(),
                    },
                ))
            }
            (TEXT, "note") => {
                let body = c
                    .child(TEXT, "note-body")
                    .map(|x| blocks(x, styles, list_styles))
                    .unwrap_or_default();
                out.push(Inline::Note(body))
            }
            (DRAW, "frame") => {
                if let Some(image) = c
                    .children
                    .iter()
                    .find(|x| x.ns == DRAW && x.name == "image")
                {
                    let url = image
                        .attr("urn:oasis:names:tc:opendocument:xmlns:xlink:1.0", "href")
                        .unwrap_or("")
                        .to_owned();
                    out.push(Inline::Image(
                        Attr::empty(),
                        Vec::new(),
                        Target {
                            url,
                            title: String::new(),
                        },
                    ));
                }
            }
            _ => out.extend(inlines(c, styles, list_styles)),
        }
    }
    out
}
fn blocks(
    n: &Node,
    styles: &HashMap<String, Style>,
    list_styles: &HashMap<String, ListStyle>,
) -> Vec<Block> {
    let mut out = Vec::new();
    for c in &n.children {
        if c.ns != TEXT && c.ns != TABLE {
            continue;
        }
        match c.name.as_str() {
            "p" => out.push(Block::Para(inlines(c, styles, list_styles))),
            "h" => {
                let level = c
                    .attr(TEXT, "outline-level")
                    .and_then(|x| x.parse().ok())
                    .unwrap_or(1)
                    .clamp(1, 6);
                out.push(Block::Header(
                    level,
                    attr_for_style(c.attr(TEXT, "style-name"), styles),
                    inlines(c, styles, list_styles),
                ))
            }
            "list" => {
                let list_style = c
                    .attr(TEXT, "style-name")
                    .and_then(|name| list_styles.get(name));
                let items = c
                    .children_named(TEXT, "list-item")
                    .map(|i| blocks(i, styles, list_styles))
                    .collect();
                out.push(if let Some(list_style) = list_style {
                    Block::OrderedList(
                        ListAttributes {
                            start: c
                                .attr(TEXT, "start-value")
                                .and_then(|value| value.parse().ok())
                                .unwrap_or(1),
                            style: list_style.style,
                            delimiter: list_style.delimiter,
                        },
                        items,
                    )
                } else {
                    Block::BulletList(items)
                })
            }
            "table" => out.push(Block::Table(Box::new(table(c, styles, list_styles)))),
            "section" => out.push(Block::Div(Attr::empty(), blocks(c, styles, list_styles))),
            _ => {}
        }
    }
    out
}
fn table(
    n: &Node,
    styles: &HashMap<String, Style>,
    list_styles: &HashMap<String, ListStyle>,
) -> Table {
    let mut head = Vec::new();
    let mut rows = Vec::new();
    for (group, row) in n
        .children
        .iter()
        .flat_map(|group| group.children.iter().map(move |row| (group, row)))
        .filter(|(_, row)| row.ns == TABLE && row.name == "table-row")
    {
        let is_header = group.name == "table-header-rows";
        let mut cells = Vec::new();
        for cell in row
            .children
            .iter()
            .filter(|x| x.ns == TABLE && (x.name == "table-cell" || x.name == "covered-table-cell"))
        {
            let rs = cell
                .attr(TABLE, "number-rows-spanned")
                .and_then(|x| x.parse().ok())
                .unwrap_or(1);
            let cs = cell
                .attr(TABLE, "number-columns-spanned")
                .and_then(|x| x.parse().ok())
                .unwrap_or(1);
            cells.push(Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: rs,
                column_span: cs,
                blocks: blocks(cell, styles, list_styles),
            });
        }
        if !cells.is_empty() {
            let r = Row {
                attr: Attr::empty(),
                cells,
            };
            if is_header {
                head.push(r)
            } else {
                rows.push(r)
            }
        }
    }
    Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: Vec::new(),
        head: TableHead {
            attr: Attr::empty(),
            rows: head,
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
fn content_root(root: &Node) -> Option<&Node> {
    if root.ns == OFFICE && matches!(root.name.as_str(), "document-content" | "document") {
        root.child(OFFICE, "body")?.child(OFFICE, "text")
    } else {
        None
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct OpenDocumentReader;
impl Reader for OpenDocumentReader {
    fn supports_extension(&self, n: &str) -> bool {
        matches!(n, "odt" | "fodt")
    }
    fn read(
        &self,
        src: &[u8],
        _: &FormatOptions,
        ctx: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let flat;
        let source = if src.starts_with(b"PK") {
            let mut package = crate::package::Package::open(
                Cursor::new(src),
                crate::package::PackageLimits::default(),
            )
            .map_err(|e| fail(e.to_string()))?;
            flat = package
                .read("content.xml")
                .map_err(|e| fail(e.to_string()))?;
            flat.as_slice()
        } else {
            src
        };
        let root = parse(source).map_err(fail)?;
        let content = content_root(&root)
            .ok_or_else(|| fail("missing office:body/office:text content subtree"))?;
        let (styles, list_styles) = collect_styles(&root);
        let mut d = Document::empty();
        d.api_version = vec![1, 23, 1, 2];
        d.blocks = blocks(content, &styles, &list_styles);
        resolve_media(&mut d.blocks, ctx, &mut d.media, &mut d.media_references);
        Ok(d)
    }
}
fn resolve_media(
    bs: &mut [Block],
    ctx: &mut ConversionContext,
    store: &mut MediaStore,
    refs: &mut Vec<MediaReference>,
) {
    for b in bs {
        match b {
            Block::Para(xs) | Block::Plain(xs) | Block::Header(_, _, xs) => {
                for x in xs {
                    if let Inline::Image(_, _, t) = x {
                        if let Ok(ResolvedResource::Embedded { asset, .. }) = ctx.resolve(&t.url) {
                            if let Some(path) = asset.logical_paths.first().cloned() {
                                refs.push(MediaReference {
                                    logical_path: path,
                                    digest: asset.digest,
                                });
                                let _ = store.insert(asset);
                            }
                        }
                    }
                }
            }
            Block::BlockQuote(xs) | Block::Div(_, xs) => resolve_media(xs, ctx, store, refs),
            Block::BulletList(is) | Block::OrderedList(_, is) => {
                for i in is {
                    resolve_media(i, ctx, store, refs)
                }
            }
            Block::Table(t) => {
                for r in t
                    .head
                    .rows
                    .iter_mut()
                    .chain(t.bodies.iter_mut().flat_map(|b| b.body_rows.iter_mut()))
                {
                    for c in &mut r.cells {
                        resolve_media(&mut c.blocks, ctx, store, refs)
                    }
                }
            }
            _ => {}
        }
    }
}

/// Serialize model blocks to the shared `office:text` subtree used by all ODF writers.
pub fn emit_content(document: &Document) -> String {
    let mut out = String::new();
    for b in &document.blocks {
        emit_block(b, &mut out)
    }
    out
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn emit_inlines(xs: &[Inline], o: &mut String) {
    for x in xs {
        match x {
            Inline::Str(s) => o.push_str(&esc(s)),
            Inline::Space => o.push(' '),
            Inline::SoftBreak | Inline::LineBreak => o.push_str("<text:line-break/>"),
            Inline::Emph(v) => {
                o.push_str("<text:span text:style-name=\"Italic\">");
                emit_inlines(v, o);
                o.push_str("</text:span>")
            }
            Inline::Strong(v) => {
                o.push_str("<text:span text:style-name=\"Bold\">");
                emit_inlines(v, o);
                o.push_str("</text:span>")
            }
            Inline::Code(_, s) => {
                o.push_str("<text:span text:style-name=\"Code\">");
                o.push_str(&esc(s));
                o.push_str("</text:span>")
            }
            Inline::Link(_, v, t) => {
                o.push_str(&format!("<text:a xlink:href=\"{}\">", esc(&t.url)));
                emit_inlines(v, o);
                o.push_str("</text:a>")
            }
            Inline::Image(_, _, t) => o.push_str(&format!(
                "<draw:frame><draw:image xlink:href=\"{}\"/></draw:frame>",
                esc(&t.url)
            )),
            Inline::Note(v) => {
                o.push_str("<text:note><text:note-body>");
                for b in v {
                    emit_block(b, o)
                }
                o.push_str("</text:note-body></text:note>")
            }
            Inline::Underline(v) => {
                o.push_str("<text:span text:style-name=\"Underline\">");
                emit_inlines(v, o);
                o.push_str("</text:span>")
            }
            _ => {}
        }
    }
}
fn emit_block(b: &Block, o: &mut String) {
    match b {
        Block::Para(xs) | Block::Plain(xs) => {
            o.push_str("<text:p>");
            emit_inlines(xs, o);
            o.push_str("</text:p>")
        }
        Block::Header(l, _, xs) => {
            o.push_str(&format!(
                "<text:h text:outline-level=\"{}\">",
                l.clamp(&1, &6)
            ));
            emit_inlines(xs, o);
            o.push_str("</text:h>")
        }
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            o.push_str("<text:list>");
            for i in items {
                o.push_str("<text:list-item>");
                for b in i {
                    emit_block(b, o)
                }
                o.push_str("</text:list-item>")
            }
            o.push_str("</text:list>")
        }
        Block::Table(t) => {
            o.push_str("<table:table>");
            for r in t
                .head
                .rows
                .iter()
                .chain(t.bodies.iter().flat_map(|b| b.body_rows.iter()))
            {
                o.push_str("<table:table-row>");
                for c in &r.cells {
                    o.push_str(&format!("<table:table-cell table:number-columns-spanned=\"{}\" table:number-rows-spanned=\"{}\">",c.column_span,c.row_span));
                    for b in &c.blocks {
                        emit_block(b, o)
                    }
                    o.push_str("</table:table-cell>")
                }
                o.push_str("</table:table-row>")
            }
            o.push_str("</table:table>")
        }
        _ => {}
    }
}
fn flat_xml(document: &Document) -> Vec<u8> {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document xmlns:office=\"{OFFICE}\" xmlns:text=\"{TEXT}\" xmlns:table=\"{TABLE}\" xmlns:draw=\"{DRAW}\" xmlns:style=\"{STYLE}\" xmlns:fo=\"{FO}\" xmlns:xlink=\"urn:oasis:names:tc:opendocument:xmlns:xlink:1.0\" office:mimetype=\"application/vnd.oasis.opendocument.text\"><office:styles/><office:automatic-styles><style:style style:name=\"Bold\"><style:text-properties fo:font-weight=\"bold\"/></style:style><style:style style:name=\"Italic\"><style:text-properties fo:font-style=\"italic\"/></style:style><style:style style:name=\"Underline\"><style:text-properties style:text-underline-style=\"solid\"/></style:style><style:style style:name=\"Code\"><style:text-properties style:font-name=\"monospace\"/></style:style></office:automatic-styles><office:body><office:text>{}</office:text></office:body></office:document>",emit_content(document)).into_bytes()
}
#[derive(Clone, Copy, Debug, Default)]
pub struct OpenDocumentWriter;
#[derive(Clone, Copy, Debug, Default)]
pub struct FodtWriter;
#[derive(Clone, Copy, Debug, Default)]
pub struct OdtWriter;
fn write_flat(name: &str, d: &Document, s: &mut dyn ArtifactSink) -> Result<(), FormatError> {
    s.write_main(&flat_xml(d))
        .map_err(|e| fail(format!("write {name}: {e}")))
}
impl Writer for OpenDocumentWriter {
    fn write(
        &self,
        d: &Document,
        _: &FormatOptions,
        _: &mut ConversionContext,
        s: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        write_flat("opendocument", d, s)
    }
}
impl Writer for FodtWriter {
    fn write(
        &self,
        d: &Document,
        _: &FormatOptions,
        _: &mut ConversionContext,
        s: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        write_flat("fodt", d, s)
    }
}
impl Writer for OdtWriter {
    fn output_kind(&self) -> crate::registry::OutputKind {
        crate::registry::OutputKind::Binary
    }
    fn write(
        &self,
        d: &Document,
        _: &FormatOptions,
        _: &mut ConversionContext,
        s: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut parts = BTreeMap::new();
        parts.insert(
            "mimetype".into(),
            b"application/vnd.oasis.opendocument.text".to_vec(),
        );
        parts.insert("content.xml".into(), flat_xml(d));
        parts.insert(
            "styles.xml".into(),
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-styles xmlns:office=\"{OFFICE}\" xmlns:style=\"{STYLE}\" xmlns:fo=\"{FO}\"><office:styles/><office:automatic-styles/></office:document-styles>").into_bytes(),
        );
        let zip = crate::package::write_deterministic(&parts).map_err(|e| fail(e.to_string()))?;
        s.write_main(&zip).map_err(|e| fail(e.to_string()))
    }
}
