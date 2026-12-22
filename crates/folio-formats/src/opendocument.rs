//! Namespace-aware OpenDocument content mapping shared by flat XML and ODT readers.
//!
//! Mapping is intentionally bounded: page layout, fields, drawings other than
//! images, tracked changes, and complex list restart semantics are not modeled.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Reader, Writer};
use base64::{Engine as _, engine::general_purpose::STANDARD};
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
    time::{SystemTime, UNIX_EPOCH},
};

const OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";
const DRAW: &str = "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0";
const FO: &str = "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0";
const STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
const MANIFEST: &str = "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0";
const XLINK: &str = "http://www.w3.org/1999/xlink";

#[derive(Clone, Debug)]
enum NodePart {
    Text(String),
    Child(usize),
}
#[derive(Clone, Debug, Default)]
struct Node {
    ns: String,
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
    parts: Vec<NodePart>,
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
            MANIFEST => "manifest",
            XLINK => "xlink",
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
    fn child_mut(&mut self, ns: &str, name: &str) -> Option<&mut Node> {
        self.children
            .iter_mut()
            .find(|n| n.ns == ns && n.name == name)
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
        MANIFEST => Some("manifest"),
        XLINK => Some("xlink"),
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
                "manifest" => MANIFEST,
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
    let mut namespace_scopes = vec![HashMap::new()];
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
                let mut namespaces = namespace_scopes.last().unwrap().clone();
                let attrs = parse_attrs(&e, r.decoder(), &mut namespaces)?;
                let (prefix, name) = local(e.name().as_ref());
                let ns = namespace_for(&prefix, &namespaces);
                stack.push(Node {
                    ns,
                    name,
                    attrs,
                    ..Node::default()
                });
                namespace_scopes.push(namespaces);
            }
            Event::Empty(e) => {
                nodes = nodes
                    .checked_add(1)
                    .ok_or("OpenDocument XML node count overflow")?;
                if nodes > 1_000_000 {
                    return Err("OpenDocument XML node limit exceeded".into());
                }
                let mut namespaces = namespace_scopes.last().unwrap().clone();
                let attrs = parse_attrs(&e, r.decoder(), &mut namespaces)?;
                let (prefix, name) = local(e.name().as_ref());
                let ns = namespace_for(&prefix, &namespaces);
                let parent = stack.last_mut().unwrap();
                let index = parent.children.len();
                parent.children.push(Node {
                    ns,
                    name,
                    attrs,
                    ..Node::default()
                });
                parent.parts.push(NodePart::Child(index));
            }
            Event::End(_) => {
                if stack.len() < 2 {
                    return Err("unexpected closing tag".into());
                }
                let n = stack.pop().unwrap();
                namespace_scopes.pop();
                let parent = stack.last_mut().unwrap();
                let index = parent.children.len();
                parent.children.push(n);
                parent.parts.push(NodePart::Child(index));
            }
            Event::Text(t) => {
                let s = t.decode().map_err(|e| e.to_string())?.into_owned();
                stack.last_mut().unwrap().parts.push(NodePart::Text(s))
            }
            Event::CData(t) => stack.last_mut().unwrap().parts.push(NodePart::Text(
                t.decode().map_err(|e| e.to_string())?.into_owned(),
            )),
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
fn safe_media_member(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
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
fn append_text(text: &str, out: &mut Vec<Inline>) {
    let mut word = String::new();
    let mut had_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !word.is_empty() {
                out.push(Inline::Str(std::mem::take(&mut word)));
            }
            had_space = true;
        } else {
            if had_space {
                out.push(Inline::Space);
                had_space = false;
            }
            word.push(ch);
        }
    }
    if !word.is_empty() {
        out.push(Inline::Str(word));
    }
    if had_space {
        out.push(Inline::Space);
    }
}
fn inlines(
    n: &Node,
    styles: &HashMap<String, Style>,
    list_styles: &HashMap<String, ListStyle>,
) -> Vec<Inline> {
    let mut out = Vec::new();
    for part in &n.parts {
        let c = match part {
            NodePart::Text(text) => {
                append_text(text, &mut out);
                continue;
            }
            NodePart::Child(index) => &n.children[*index],
        };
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
                let style_name = c.attr(TEXT, "style-name");
                let attributes = attr_for_style(style_name, styles);
                let nested = inlines(c, styles, list_styles);
                if attributes.classes.iter().any(|x| x == "odf-bold") {
                    out.push(Inline::Strong(nested))
                } else if attributes.classes.iter().any(|x| x == "odf-italic") {
                    out.push(Inline::Emph(nested))
                } else {
                    out.extend(nested)
                }
            }
            (TEXT, "a") => {
                let u = c.attr(XLINK, "href").unwrap_or("").to_owned();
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
                    let url = image.attr(XLINK, "href").unwrap_or("").to_owned();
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
fn paragraphs_to_plain(blocks: &mut [Block]) {
    for block in blocks {
        if let Block::Para(inlines) = block {
            *block = Block::Plain(std::mem::take(inlines));
        }
    }
}
fn heading_identifier(inlines: &[Inline]) -> String {
    let mut text = String::new();
    fn collect(inlines: &[Inline], text: &mut String) {
        for inline in inlines {
            match inline {
                Inline::Str(value) => text.push_str(value),
                Inline::Space | Inline::SoftBreak | Inline::LineBreak => text.push(' '),
                Inline::Emph(children)
                | Inline::Strong(children)
                | Inline::Underline(children)
                | Inline::Strikeout(children)
                | Inline::Superscript(children)
                | Inline::Subscript(children)
                | Inline::SmallCaps(children)
                | Inline::Span(_, children)
                | Inline::Quoted(_, children)
                | Inline::Cite(_, children) => collect(children, text),
                _ => {}
            }
        }
    }
    collect(inlines, &mut text);
    let mut identifier = String::new();
    let mut separator = false;
    for ch in text.chars().flat_map(char::to_lowercase) {
        if ch.is_alphanumeric() || ch == '_' || ch == '-' {
            if separator && !identifier.is_empty() {
                identifier.push('-');
            }
            separator = false;
            identifier.push(ch);
        } else {
            separator = true;
        }
    }
    identifier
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
                let content = inlines(c, styles, list_styles);
                let mut attr = attr_for_style(c.attr(TEXT, "style-name"), styles);
                attr.identifier = heading_identifier(&content);
                out.push(Block::Header(level, attr, content))
            }
            "list" => {
                let list_style = c
                    .attr(TEXT, "style-name")
                    .and_then(|name| list_styles.get(name));
                let items = c
                    .children_named(TEXT, "list-item")
                    .map(|i| {
                        let mut blocks = blocks(i, styles, list_styles);
                        if !blocks.iter().any(|block| {
                            matches!(block, Block::BulletList(_) | Block::OrderedList(_, _))
                        }) {
                            paragraphs_to_plain(&mut blocks);
                        }
                        blocks
                    })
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
            let mut cell_blocks = blocks(cell, styles, list_styles);
            paragraphs_to_plain(&mut cell_blocks);
            cells.push(Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: rs,
                column_span: cs,
                blocks: cell_blocks,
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
    let column_count = head
        .iter()
        .chain(&rows)
        .map(|row| {
            row.cells
                .iter()
                .map(|cell| cell.column_span.max(1) as usize)
                .sum()
        })
        .max()
        .unwrap_or(0);
    for row in &mut rows {
        let occupied: usize = row
            .cells
            .iter()
            .map(|cell| cell.column_span.max(1) as usize)
            .sum();
        for _ in occupied..column_count {
            row.cells.push(Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: Vec::new(),
            });
        }
    }
    Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: vec![
            ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            };
            column_count
        ],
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
fn content_root_mut(root: &mut Node) -> Option<&mut Node> {
    if root.ns == OFFICE && matches!(root.name.as_str(), "document-content" | "document") {
        root.child_mut(OFFICE, "body")?.child_mut(OFFICE, "text")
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
        let mut package_media = HashMap::new();
        let is_package = src.starts_with(b"PK");
        let (mut root, supplementary_styles) = if is_package {
            let mut package = crate::package::Package::open(
                Cursor::new(src),
                crate::package::PackageLimits::default(),
            )
            .map_err(|e| fail(e.to_string()))?;
            let manifest_bytes = package
                .read("META-INF/manifest.xml")
                .map_err(|e| fail(format!("missing package manifest: {e}")))?;
            let manifest = parse_manifest(&manifest_bytes).map_err(fail)?;
            let content = package
                .read("content.xml")
                .map_err(|e| fail(e.to_string()))?;
            let content_root = parse(&content).map_err(fail)?;
            let referenced_media = image_paths(&content_root);
            let media_manifest = manifest
                .iter()
                .filter(|(path, _)| referenced_media.contains(path.as_str()))
                .map(|(path, media_type)| (path.clone(), media_type.clone()))
                .collect();
            let assets = package
                .extract_media(&media_manifest)
                .map_err(|e| fail(e.to_string()))?;
            for asset in assets {
                let primary = asset.logical_paths.first().cloned().unwrap_or_default();
                let registered = ctx
                    .register_internal(
                        primary.clone(),
                        asset.media_type.clone(),
                        asset.bytes.to_vec(),
                    )
                    .map_err(|e| fail(e.to_string()))?;
                for path in asset.logical_paths {
                    let mut path_asset = registered.clone();
                    path_asset.logical_paths = vec![path.clone()];
                    package_media.insert(path, path_asset);
                }
            }
            let extra = match package.read("styles.xml") {
                Ok(styles) => Some(parse(&styles).map_err(fail)?),
                Err(crate::package::PackageError::InvalidName(_)) => None,
                Err(e) => return Err(fail(format!("read styles.xml: {e}"))),
            };
            (content_root, extra)
        } else {
            (parse(src).map_err(fail)?, None)
        };
        if !is_package {
            let content = content_root_mut(&mut root)
                .ok_or_else(|| fail("missing office:body/office:text content subtree"))?;
            register_flat_binary_images(content, ctx, &mut package_media).map_err(fail)?;
        }
        let content = content_root(&root)
            .ok_or_else(|| fail("missing office:body/office:text content subtree"))?;
        let (mut styles, mut list_styles) = supplementary_styles
            .as_ref()
            .map(collect_styles)
            .unwrap_or_default();
        let (content_styles, content_lists) = collect_styles(&root);
        styles.extend(content_styles);
        list_styles.extend(content_lists);
        let mut d = Document::empty();
        d.api_version = vec![1, 23, 1, 2];
        d.blocks = blocks(content, &styles, &list_styles);
        resolve_media(
            &mut d.blocks,
            ctx,
            &package_media,
            is_package,
            &mut d.media,
            &mut d.media_references,
        );
        Ok(d)
    }
}
fn register_flat_binary_images(
    root: &mut Node,
    ctx: &mut ConversionContext,
    media: &mut HashMap<String, MediaAsset>,
) -> Result<(), String> {
    fn visit(
        node: &mut Node,
        ctx: &mut ConversionContext,
        media: &mut HashMap<String, MediaAsset>,
        next: &mut usize,
    ) -> Result<(), String> {
        if node.ns == DRAW && node.name == "image" {
            if let Some(binary) = node.child(OFFICE, "binary-data") {
                let encoded = binary
                    .parts
                    .iter()
                    .filter_map(|part| match part {
                        NodePart::Text(text) => Some(text.as_str()),
                        NodePart::Child(_) => None,
                    })
                    .collect::<String>();
                let bytes = STANDARD
                    .decode(encoded.split_whitespace().collect::<String>())
                    .map_err(|error| format!("invalid embedded OpenDocument image: {error}"))?;
                let (extension, media_type) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                    ("png", "image/png")
                } else {
                    return Err("unsupported embedded OpenDocument image format".into());
                };
                *next += 1;
                let path = format!("Pictures/image{}.{}", *next, extension);
                let asset = ctx
                    .register_internal(path.clone(), Some(media_type.into()), bytes)
                    .map_err(|error| error.to_string())?;
                if let Some((_, href)) =
                    node.attrs.iter_mut().find(|(name, _)| name == "xlink:href")
                {
                    *href = path.clone();
                } else {
                    node.attrs.push(("xlink:href".into(), path.clone()));
                }
                media.insert(path, asset);
            }
        }
        for child in &mut node.children {
            visit(child, ctx, media, next)?;
        }
        Ok(())
    }
    visit(root, ctx, media, &mut 0)
}

fn parse_manifest(xml: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let root = parse(xml)?;
    if root.ns != MANIFEST || root.name != "manifest" {
        return Err("invalid ODT manifest root".into());
    }
    let mut entries = BTreeMap::new();
    for entry in root.children_named(MANIFEST, "file-entry") {
        let path = entry.attr(MANIFEST, "full-path").unwrap_or("");
        if path.is_empty() || path == "/" || path.ends_with('/') {
            continue;
        }
        if !safe_media_member(path) {
            return Err(format!("unsafe package member name {path:?}"));
        }
        let media_type = entry.attr(MANIFEST, "media-type").unwrap_or("");
        if entries
            .insert(path.to_owned(), media_type.to_owned())
            .is_some()
        {
            return Err(format!("duplicate ODT manifest entry {path:?}"));
        }
    }
    Ok(entries)
}
fn image_paths(root: &Node) -> std::collections::HashSet<String> {
    fn collect(node: &Node, paths: &mut std::collections::HashSet<String>) {
        if node.ns == DRAW
            && node.name == "image"
            && let Some(path) = node.attr(XLINK, "href")
            && !path.starts_with("data:")
        {
            paths.insert(path.to_owned());
        }
        for child in &node.children {
            collect(child, paths);
        }
    }

    let mut paths = std::collections::HashSet::new();
    collect(root, &mut paths);
    paths
}

fn resolve_media(
    bs: &mut [Block],
    ctx: &mut ConversionContext,
    package_media: &HashMap<String, MediaAsset>,
    package_input: bool,
    store: &mut MediaStore,
    refs: &mut Vec<MediaReference>,
) {
    for b in bs {
        match b {
            Block::Para(xs) | Block::Plain(xs) | Block::Header(_, _, xs) => {
                for x in xs {
                    if let Inline::Image(_, _, t) = x {
                        let resolved = package_media.get(&t.url).cloned().map(Ok).or_else(|| {
                            if package_input
                                && !t
                                    .url
                                    .get(..5)
                                    .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
                            {
                                return None;
                            }
                            match ctx.resolve(&t.url) {
                                Ok(ResolvedResource::Embedded { asset, .. }) => Some(Ok(asset)),
                                Ok(ResolvedResource::Remote(_)) => None,
                                Err(error) => Some(Err(error)),
                            }
                        });
                        if let Some(Ok(asset)) = resolved {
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
            Block::BlockQuote(xs) | Block::Div(_, xs) => {
                resolve_media(xs, ctx, package_media, package_input, store, refs)
            }
            Block::BulletList(is) | Block::OrderedList(_, is) => {
                for i in is {
                    resolve_media(i, ctx, package_media, package_input, store, refs)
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
                        resolve_media(
                            &mut c.blocks,
                            ctx,
                            package_media,
                            package_input,
                            store,
                            refs,
                        )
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
            o.push_str("<text:p text:style-name=\"Text_20_body\">");
            emit_inlines(xs, o);
            o.push_str("</text:p>")
        }
        Block::Header(l, _, xs) => {
            let level = l.clamp(&1, &6);
            o.push_str(&format!(
                "<text:h text:style-name=\"Heading_20_{level}\" text:outline-level=\"{level}\">",
            ));
            emit_inlines(xs, o);
            o.push_str("</text:h>")
        }
        Block::BulletList(items) => {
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
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document xmlns:office=\"{OFFICE}\" xmlns:text=\"{TEXT}\" xmlns:table=\"{TABLE}\" xmlns:draw=\"{DRAW}\" xmlns:style=\"{STYLE}\" xmlns:fo=\"{FO}\" xmlns:xlink=\"{XLINK}\" office:mimetype=\"application/vnd.oasis.opendocument.text\"><office:styles/><office:automatic-styles><style:style style:name=\"Bold\"><style:text-properties fo:font-weight=\"bold\"/></style:style><style:style style:name=\"Italic\"><style:text-properties fo:font-style=\"italic\"/></style:style><style:style style:name=\"Underline\"><style:text-properties style:text-underline-style=\"solid\"/></style:style><style:style style:name=\"Code\"><style:text-properties style:font-name=\"monospace\"/></style:style></office:automatic-styles><office:body><office:text>{}</office:text></office:body></office:document>",emit_content(document)).into_bytes()
}
// Intrinsic dimensions are supported only for PNG data images. Other image
// formats and non-embedded resources retain the historical bounded fallback.
fn fodt_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.get(8..12)? != 13_u32.to_be_bytes()
        || bytes.get(12..16)? != b"IHDR"
        || bytes.len() < 24
    {
        return None;
    }
    let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
    (width > 0 && width <= 0x7fff_ffff && height > 0 && height <= 0x7fff_ffff)
        .then_some((width, height))
}

fn fodt_attr_dimension<'a>(attr: &'a Attr, key: &str) -> Option<&'a str> {
    attr.key_values
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

fn fodt_png_image_dimensions(attr: &Attr, bytes: &[u8]) -> Option<(String, String)> {
    let (pixel_width, pixel_height) = fodt_png_dimensions(bytes)?;
    match (
        fodt_attr_dimension(attr, "width"),
        fodt_attr_dimension(attr, "height"),
    ) {
        (Some(width), Some(height)) => Some((width.to_owned(), height.to_owned())),
        (None, None) => Some((format!("{pixel_width}.0pt"), format!("{pixel_height}.0pt"))),
        (width, height) => {
            let (given, is_width) = match (width, height) {
                (Some(value), None) => (value, true),
                (None, Some(value)) => (value, false),
                _ => return None,
            };
            let (value, unit) = ["pt", "in", "cm", "mm", "px"]
                .iter()
                .find_map(|unit| given.strip_suffix(unit).map(|number| (number, *unit)))?;
            let value = value.trim().parse::<f64>().ok()?;
            if !value.is_finite() || value <= 0.0 {
                return None;
            }
            let given_inches = match unit {
                "pt" => value / 72.0,
                "in" => value,
                "cm" => value / 2.54,
                "mm" => value / 25.4,
                "px" => value / 96.0,
                _ => unreachable!(),
            };
            let (intrinsic_given, intrinsic_other) = if is_width {
                (pixel_width, pixel_height)
            } else {
                (pixel_height, pixel_width)
            };
            let other_inches =
                given_inches * f64::from(intrinsic_other) / f64::from(intrinsic_given);
            let unrounded_given_inches = given_inches;
            let rounded_given_inches = format!("{unrounded_given_inches:.5}");
            let given_inches = rounded_given_inches
                .trim_end_matches('0')
                .trim_end_matches('.');
            let given_inches = if given_inches
                .parse::<f64>()
                .is_ok_and(|rounded| rounded > 0.0)
            {
                given_inches.to_owned()
            } else {
                format!("{unrounded_given_inches:?}")
            };
            let other_inches = format!("{other_inches:?}");
            if is_width {
                Some((format!("{given_inches}in"), format!("{other_inches}in")))
            } else {
                Some((format!("{other_inches}in"), format!("{given_inches}in")))
            }
        }
    }
}
fn fodt_inlines(
    inlines: &[Inline],
    out: &mut String,
    context: &mut ConversionContext,
    image_number: &mut usize,
) -> Result<(), FormatError> {
    for inline in inlines {
        match inline {
            Inline::Image(attr, _, target) => {
                *image_number += 1;
                let data_asset = if target
                    .url
                    .get(..5)
                    .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
                {
                    let resolved = context
                        .resolve(&target.url)
                        .map_err(|error| FormatError::new("fodt", error.to_string()))?;
                    let ResolvedResource::Embedded { asset, .. } = resolved else {
                        return Err(FormatError::new(
                            "fodt",
                            "data image did not resolve to embedded bytes",
                        ));
                    };
                    Some(asset)
                } else {
                    None
                };
                let (width, height) = data_asset
                    .as_ref()
                    .and_then(|asset| fodt_png_image_dimensions(attr, &asset.bytes))
                    .unwrap_or_else(|| {
                        (
                            fodt_attr_dimension(attr, "width")
                                .unwrap_or("1.0pt")
                                .to_owned(),
                            fodt_attr_dimension(attr, "height")
                                .unwrap_or("1.0pt")
                                .to_owned(),
                        )
                    });
                out.push_str(&format!("<draw:frame draw:name=\"img{}\" text:anchor-type=\"as-char\" svg:width=\"{}\" svg:height=\"{}\">", image_number, esc(&width), esc(&height)));
                if let Some(asset) = data_asset {
                    let mime = asset
                        .media_type
                        .as_deref()
                        .unwrap_or("application/octet-stream");
                    let encoded = STANDARD.encode(&asset.bytes);
                    let wrapped = encoded
                        .as_bytes()
                        .chunks(76)
                        .map(std::str::from_utf8)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|error| FormatError::new("fodt", error.to_string()))?
                        .join("\n");
                    out.push_str(&format!("<draw:image draw:mime-type=\"{}\"><office:binary-data>{}</office:binary-data></draw:image></draw:frame>", esc(mime), wrapped));
                } else {
                    out.push_str(&format!(
                        "<draw:image xlink:href=\"{}\"/></draw:frame>",
                        esc(&target.url)
                    ));
                }
            }
            Inline::Emph(children) => {
                out.push_str("<text:span text:style-name=\"Italic\">");
                fodt_inlines(children, out, context, image_number)?;
                out.push_str("</text:span>");
            }
            Inline::Strong(children) => {
                out.push_str("<text:span text:style-name=\"Bold\">");
                fodt_inlines(children, out, context, image_number)?;
                out.push_str("</text:span>");
            }
            Inline::Underline(children) => {
                out.push_str("<text:span text:style-name=\"Underline\">");
                fodt_inlines(children, out, context, image_number)?;
                out.push_str("</text:span>");
            }
            Inline::Code(_, text) => out.push_str(&format!(
                "<text:span text:style-name=\"Code\">{}</text:span>",
                esc(text)
            )),
            Inline::Link(_, children, target) => {
                out.push_str(&format!("<text:a xlink:href=\"{}\">", esc(&target.url)));
                fodt_inlines(children, out, context, image_number)?;
                out.push_str("</text:a>");
            }
            Inline::Str(text) => out.push_str(&esc(text)),
            Inline::Space => out.push(' '),
            Inline::SoftBreak | Inline::LineBreak => out.push_str("<text:line-break/>"),
            Inline::Note(blocks) => {
                out.push_str("<text:note><text:note-body>");
                for block in blocks {
                    emit_fodt_block(block, out, context, image_number)?;
                }
                out.push_str("</text:note-body></text:note>");
            }
            _ => {}
        }
    }
    Ok(())
}
fn emit_fodt_rows(
    rows: &[Row],
    out: &mut String,
    context: &mut ConversionContext,
    image_number: &mut usize,
) -> Result<(), FormatError> {
    for row in rows {
        out.push_str("<table:table-row>");
        for cell in &row.cells {
            out.push_str(&format!("<table:table-cell table:number-columns-spanned=\"{}\" table:number-rows-spanned=\"{}\">", cell.column_span, cell.row_span));
            for block in &cell.blocks {
                emit_fodt_block(block, out, context, image_number)?;
            }
            out.push_str("</table:table-cell>");
        }
        out.push_str("</table:table-row>");
    }
    Ok(())
}
fn emit_fodt_block(
    block: &Block,
    out: &mut String,
    context: &mut ConversionContext,
    image_number: &mut usize,
) -> Result<(), FormatError> {
    match block {
        Block::Para(inlines) | Block::Plain(inlines) => {
            out.push_str("<text:p>");
            fodt_inlines(inlines, out, context, image_number)?;
            out.push_str("</text:p>");
        }
        Block::Header(level, _, inlines) => {
            out.push_str(&format!(
                "<text:h text:outline-level=\"{}\">",
                level.clamp(&1, &6)
            ));
            fodt_inlines(inlines, out, context, image_number)?;
            out.push_str("</text:h>");
        }
        Block::CodeBlock(_, code) => {
            let mut lines = code.split('\n').peekable();
            while let Some(line) = lines.next() {
                if line.is_empty() && lines.peek().is_none() && code.ends_with('\n') {
                    break;
                }
                out.push_str("<text:p text:style-name=\"Preformatted_20_Text\">");
                out.push_str(&esc(line));
                out.push_str("</text:p>");
            }
        }
        Block::BulletList(items) => {
            out.push_str("<text:list>");
            for item in items {
                out.push_str("<text:list-item>");
                for block in item {
                    emit_fodt_block(block, out, context, image_number)?;
                }
                out.push_str("</text:list-item>");
            }
            out.push_str("</text:list>");
        }
        Block::Table(table) => {
            for block in &table.caption.long {
                if let Block::Plain(inlines) | Block::Para(inlines) = block {
                    out.push_str("<text:p text:style-name=\"TableCaption\">");
                    fodt_inlines(inlines, out, context, image_number)?;
                    out.push_str("</text:p>");
                } else {
                    emit_fodt_block(block, out, context, image_number)?;
                }
            }
            out.push_str("<table:table>");
            if !table.head.rows.is_empty() {
                out.push_str("<table:table-header-rows>");
                emit_fodt_rows(&table.head.rows, out, context, image_number)?;
                out.push_str("</table:table-header-rows>");
            }
            for body in &table.bodies {
                emit_fodt_rows(&body.body_rows, out, context, image_number)?;
            }
            out.push_str("</table:table>");
        }
        _ => {}
    }
    Ok(())
}
fn fodt_meta_inlines(inlines: &[Inline], text: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(part) | Inline::Code(_, part) => text.push_str(part),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => text.push(' '),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Span(_, children)
            | Inline::Image(_, children, _) => fodt_meta_inlines(children, text),
            Inline::Math(_, _) | Inline::RawInline(_, _) | Inline::Note(_) => {}
        }
    }
}

fn fodt_meta_text(value: &MetaValue) -> String {
    match value {
        MetaValue::String(text) => text.clone(),
        MetaValue::Inlines(inlines) => {
            let mut text = String::new();
            fodt_meta_inlines(inlines, &mut text);
            text
        }
        MetaValue::List(values) => values
            .iter()
            .map(fodt_meta_text)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        MetaValue::Bool(value) => value.to_string(),
        MetaValue::Map(_) | MetaValue::Blocks(_) => String::new(),
    }
}

fn fodt_meta_list_text(value: &MetaValue, separator: &str) -> String {
    match value {
        MetaValue::List(values) => values
            .iter()
            .map(fodt_meta_text)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(separator),
        value => fodt_meta_text(value),
    }
}

fn fodt_utc_timestamp(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let seconds_of_day = seconds % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds_of_day / 3_600,
        seconds_of_day % 3_600 / 60,
        seconds_of_day % 60
    )
}

fn fodt_metadata(document: &Document) -> String {
    let timestamp = fodt_utc_timestamp(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs()),
    );
    let mut output =
        String::from("<office:meta>\n    <meta:generator>Pandoc/3.14</meta:generator>");
    for (key, element) in [
        ("title", "dc:title"),
        ("description", "dc:description"),
        ("subject", "dc:subject"),
    ] {
        let value = document
            .metadata
            .get(key)
            .map(fodt_meta_text)
            .unwrap_or_default();
        output.push_str("\n    ");
        if value.is_empty() {
            output.push_str(&format!("<{element} />"));
        } else {
            output.push_str(&format!("<{element}>{}</{element}>", esc(&value)));
        }
    }
    let keywords = document
        .metadata
        .get("keywords")
        .map(|value| fodt_meta_list_text(value, ", "))
        .unwrap_or_default();
    output.push_str("\n    ");
    if keywords.is_empty() {
        output.push_str("<meta:keyword />");
    } else {
        output.push_str(&format!("<meta:keyword>{}</meta:keyword>", esc(&keywords)));
    }
    let author = document
        .metadata
        .get("author")
        .map(|value| fodt_meta_list_text(value, "; "))
        .unwrap_or_default();
    output.push_str("\n    ");
    if author.is_empty() {
        output.push_str("<meta:initial-creator />");
        output.push_str("\n    <dc:creator />");
    } else {
        let author = esc(&author);
        output.push_str(&format!(
            "<meta:initial-creator>{author}</meta:initial-creator>"
        ));
        output.push_str(&format!("\n    <dc:creator>{author}</dc:creator>"));
    }
    output.push_str(&format!(
        "\n    <meta:creation-date>{timestamp}</meta:creation-date>\n    <dc:date>{timestamp}</dc:date>"
    ));
    if let Some(value) = document.metadata.get("date") {
        let value = fodt_meta_text(value);
        if !value.is_empty() {
            output.push_str(&format!(
                "\n    <meta:user-defined meta:name=\"date\" meta:value-type=\"string\">{}</meta:user-defined>",
                esc(&value)
            ));
        }
    }
    output.push_str("\n  </office:meta>");
    output
}

fn fodt_xml(document: &Document, context: &mut ConversionContext) -> Result<Vec<u8>, FormatError> {
    let mut content = String::new();
    let mut image_number = 0usize;
    for block in &document.blocks {
        emit_fodt_block(block, &mut content, context, &mut image_number)?;
    }
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document office:mimetype=\"application/vnd.oasis.opendocument.text\" office:version=\"1.3\" xmlns:calcext=\"urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0\" xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\" xmlns:css3t=\"http://www.w3.org/TR/css3-text/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dom=\"http://www.w3.org/2001/xml-events\" xmlns:dr3d=\"urn:oasis:names:tc:opendocument:xmlns:dr3d:1.0\" xmlns:draw=\"{DRAW}\" xmlns:drawooo=\"http://openoffice.org/2010/draw\" xmlns:fo=\"{FO}\" xmlns:form=\"urn:oasis:names:tc:opendocument:xmlns:form:1.0\" xmlns:grddl=\"http://www.w3.org/2003/g/data-view#\" xmlns:math=\"http://www.w3.org/1998/Math/MathML\" xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\" xmlns:of=\"urn:oasis:names:tc:opendocument:xmlns:of:1.2\" xmlns:office=\"{OFFICE}\" xmlns:officeooo=\"http://openoffice.org/2009/office\" xmlns:ooo=\"http://openoffice.org/2004/office\" xmlns:oooc=\"http://openoffice.org/2004/calc\" xmlns:ooow=\"http://openoffice.org/2004/writer\" xmlns:rpt=\"http://openoffice.org/2005/report\" xmlns:script=\"urn:oasis:names:tc:opendocument:xmlns:script:1.0\" xmlns:style=\"{STYLE}\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:table=\"{TABLE}\" xmlns:tableooo=\"http://openoffice.org/2009/table\" xmlns:text=\"{TEXT}\" xmlns:xforms=\"http://www.w3.org/2002/xforms\" xmlns:xhtml=\"http://www.w3.org/1999/xhtml\" xmlns:xlink=\"{XLINK}\" xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">{}<office:styles/><office:automatic-styles><style:style style:name=\"Bold\"><style:text-properties fo:font-weight=\"bold\"/></style:style><style:style style:name=\"Italic\"><style:text-properties fo:font-style=\"italic\"/></style:style><style:style style:name=\"Underline\"><style:text-properties style:text-underline-style=\"solid\"/></style:style><style:style style:name=\"Code\"><style:text-properties style:font-name=\"monospace\"/></style:style></office:automatic-styles><office:body><office:text>{}</office:text></office:body></office:document>",
        fodt_metadata(document),
        content
    )
    .into_bytes())
}
#[derive(Clone, Copy, Debug, Default)]
pub struct OpenDocumentWriter;
#[derive(Clone, Copy, Debug, Default)]
pub struct FodtWriter;
fn contains_ordered_inline(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Quoted(_, children)
        | Inline::Span(_, children) => contains_ordered_inline(children),
        Inline::Cite(_, children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _) => contains_ordered_inline(children),
        Inline::Note(blocks) => contains_ordered_list(blocks),
        _ => false,
    })
}
fn contains_ordered_rows(rows: &[Row]) -> bool {
    rows.iter().any(|row| {
        row.cells
            .iter()
            .any(|cell| contains_ordered_list(&cell.blocks))
    })
}
fn contains_ordered_list(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::OrderedList(_, _) => true,
        Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
            contains_ordered_inline(inlines)
        }
        Block::LineBlock(lines) => lines.iter().any(|line| contains_ordered_inline(line)),
        Block::BlockQuote(children) | Block::Div(_, children) => contains_ordered_list(children),
        Block::BulletList(items) => items.iter().any(|item| contains_ordered_list(item)),
        Block::DefinitionList(items) => items.iter().any(|(term, definitions)| {
            contains_ordered_inline(term)
                || definitions
                    .iter()
                    .any(|definition| contains_ordered_list(definition))
        }),
        Block::Figure(_, caption, children) => {
            caption
                .short
                .as_deref()
                .is_some_and(contains_ordered_inline)
                || contains_ordered_list(&caption.long)
                || contains_ordered_list(children)
        }
        Block::Table(table) => {
            table
                .caption
                .short
                .as_deref()
                .is_some_and(contains_ordered_inline)
                || contains_ordered_list(&table.caption.long)
                || contains_ordered_rows(&table.head.rows)
                || table.bodies.iter().any(|body| {
                    contains_ordered_rows(&body.intermediate_head)
                        || contains_ordered_rows(&body.body_rows)
                })
                || contains_ordered_rows(&table.foot.rows)
        }
        _ => false,
    })
}
fn write_flat(name: &str, d: &Document, s: &mut dyn ArtifactSink) -> Result<(), FormatError> {
    if contains_ordered_list(&d.blocks) {
        return Err(fail(format!(
            "{name} writer does not support ordered-list numbering metadata"
        )));
    }
    s.write_main(&flat_xml(d))
        .map_err(|e| fail(format!("write {name}: {e}")))
}
impl Writer for OpenDocumentWriter {
    fn write(
        &self,
        d: &Document,
        options: &FormatOptions,
        _: &mut ConversionContext,
        s: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if options.standalone {
            return write_flat("opendocument", d, s);
        }
        if contains_ordered_list(&d.blocks) {
            return Err(fail(
                "opendocument writer does not support ordered-list numbering metadata",
            ));
        }
        s.write_main(emit_content(d).as_bytes())
            .map_err(|e| fail(format!("write opendocument fragment: {e}")))
    }
}
impl Writer for FodtWriter {
    fn write(
        &self,
        d: &Document,
        _: &FormatOptions,
        context: &mut ConversionContext,
        s: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if contains_ordered_list(&d.blocks) {
            return Err(fail(
                "fodt writer does not support ordered-list numbering metadata",
            ));
        }
        let xml = fodt_xml(d, context)?;
        s.write_main(&xml)
            .map_err(|e| fail(format!("write fodt: {e}")))
    }
}

#[cfg(test)]
mod fodt_metadata_tests {
    use super::*;

    // Pinned Pandoc 3.14 probe: `| Head |\n| --- |\n| cell |\n\n: Caption\n`
    // emits the caption paragraph before a table whose head row is inside
    // `table:table-header-rows`; generated table/cell styles remain out of scope.
    #[test]
    fn writes_table_caption_and_header_group_in_office_text_order() {
        let paragraph = |text: &str| Block::Plain(vec![Inline::Str(text.into())]);
        let cell = |text: &str| Cell {
            attr: Attr::empty(),
            alignment: Alignment::Default,
            row_span: 1,
            column_span: 1,
            blocks: vec![paragraph(text)],
        };
        let row = |text: &str| Row {
            attr: Attr::empty(),
            cells: vec![cell(text)],
        };
        let table = Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: vec![paragraph("Caption")],
            },
            columns: Vec::new(),
            head: TableHead {
                attr: Attr::empty(),
                rows: vec![row("Head")],
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: vec![row("cell")],
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        };
        let mut document = Document::empty();
        document.blocks.push(Block::Table(Box::new(table)));
        let mut context = ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let xml = String::from_utf8(fodt_xml(&document, &mut context).unwrap()).unwrap();
        let office_text = xml
            .split("<office:text>")
            .nth(1)
            .unwrap()
            .split("</office:text>")
            .next()
            .unwrap();
        assert_eq!(
            office_text,
            "<text:p text:style-name=\"TableCaption\">Caption</text:p><table:table><table:table-header-rows><table:table-row><table:table-cell table:number-columns-spanned=\"1\" table:number-rows-spanned=\"1\"><text:p>Head</text:p></table:table-cell></table:table-row></table:table-header-rows><table:table-row><table:table-cell table:number-columns-spanned=\"1\" table:number-rows-spanned=\"1\"><text:p>cell</text:p></table:table-cell></table:table-row></table:table>"
        );
    }

    #[test]
    fn fodt_timestamp_uses_utc_iso8601_seconds() {
        assert_eq!(fodt_utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(fodt_utc_timestamp(1_798_761_599), "2026-12-31T23:59:59Z");
    }

    #[test]
    fn projects_document_metadata_into_office_meta() {
        let mut document = Document::empty();
        document.metadata.insert(
            "title".into(),
            MetaValue::Inlines(vec![Inline::Str("A & B".into())]),
        );
        document.metadata.insert(
            "description".into(),
            MetaValue::Inlines(vec![Inline::Str("Short description".into())]),
        );
        document.metadata.insert(
            "subject".into(),
            MetaValue::Inlines(vec![Inline::Str("Topic".into())]),
        );
        document.metadata.insert(
            "author".into(),
            MetaValue::List(vec![
                MetaValue::String("Ada".into()),
                MetaValue::String("Grace".into()),
            ]),
        );
        document.metadata.insert(
            "keywords".into(),
            MetaValue::List(vec![
                MetaValue::String("odt".into()),
                MetaValue::String("fodt".into()),
            ]),
        );
        document.metadata.insert(
            "date".into(),
            MetaValue::Inlines(vec![Inline::Str("2026-12-19".into())]),
        );

        let metadata = fodt_metadata(&document);
        assert!(metadata.starts_with(
            "<office:meta>\n    <meta:generator>Pandoc/3.14</meta:generator>\n    <dc:title>A &amp; B</dc:title>\n    <dc:description>Short description</dc:description>\n    <dc:subject>Topic</dc:subject>\n    <meta:keyword>odt, fodt</meta:keyword>\n    <meta:initial-creator>Ada; Grace</meta:initial-creator>\n    <dc:creator>Ada; Grace</dc:creator>\n    <meta:creation-date>"
        ));
        assert!(metadata.contains("</meta:creation-date>\n    <dc:date>"));
        assert!(metadata.ends_with(
            "</dc:date>\n    <meta:user-defined meta:name=\"date\" meta:value-type=\"string\">2026-12-19</meta:user-defined>\n  </office:meta>"
        ));
        let mut context = ConversionContext::new(folio_core::resource::ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let xml = String::from_utf8(fodt_xml(&document, &mut context).unwrap()).unwrap();
        assert!(xml.find("<office:meta>").unwrap() < xml.find("<office:styles/>").unwrap());
    }
}
