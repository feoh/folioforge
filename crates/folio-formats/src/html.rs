//! HTML 4/5 writers and the HTML5-tree-based reader.

mod reader;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Alignment, Attr, Block, Caption, DiagnosticCode, Document, Inline, MathType, MetaValue,
    QuoteType, Table,
};
use folio_core::resource::ConversionContext;
pub use reader::HtmlReader;

#[derive(Clone, Debug)]
enum Node {
    Text(String),
    Raw(String),
    Element {
        name: &'static str,
        attrs: Vec<(String, String)>,
        children: Vec<Node>,
        void: bool,
    },
}
impl Node {
    fn text(s: impl Into<String>) -> Self {
        Self::Text(s.into())
    }
    fn element(name: &'static str, attrs: Vec<(String, String)>, children: Vec<Node>) -> Self {
        Self::Element {
            name,
            attrs,
            children,
            void: false,
        }
    }
    fn void(name: &'static str, attrs: Vec<(String, String)>) -> Self {
        Self::Element {
            name,
            attrs,
            children: Vec::new(),
            void: true,
        }
    }
    fn serialize(&self, out: &mut String, _html5: bool) {
        match self {
            Self::Text(s) => text_escape(s, out),
            Self::Raw(s) => out.push_str(s),
            Self::Element {
                name,
                attrs,
                children,
                void,
            } => {
                out.push('<');
                out.push_str(name);
                for (key, value) in attrs {
                    out.push(' ');
                    out.push_str(key);
                    out.push_str("=\"");
                    attr_escape(value, out);
                    out.push('"');
                }
                if *void {
                    out.push_str(" />");
                    if matches!(*name, "br" | "hr") {
                        out.push('\n');
                    }
                } else {
                    out.push('>');
                    for child in children {
                        child.serialize(out, _html5);
                    }
                    out.push_str("</");
                    out.push_str(name);
                    out.push('>');
                }
            }
        }
    }
}
fn text_escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}
fn attr_escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
}
fn attrs(a: &Attr) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if !a.identifier.is_empty() {
        v.push(("id".into(), a.identifier.clone()));
    }
    if !a.classes.is_empty() {
        v.push(("class".into(), a.classes.join(" ")));
    }
    v.extend(
        a.key_values
            .iter()
            .filter(|(name, _)| valid_attribute_name(name))
            .cloned(),
    );
    v
}
fn valid_attribute_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':'))
}
fn inline(nodes: &[Inline], notes: &mut Vec<Vec<Block>>, html5: bool) -> Vec<Node> {
    nodes
        .iter()
        .flat_map(|i| match i {
            Inline::Str(s) => vec![Node::text(s)],
            Inline::Space => vec![Node::text(" ")],
            Inline::SoftBreak => vec![Node::text("\n")],
            Inline::LineBreak => vec![Node::void("br", vec![])],
            Inline::Emph(x) => wrap("em", inline(x, notes, html5)),
            Inline::Underline(x) => wrap("u", inline(x, notes, html5)),
            Inline::Strong(x) => wrap("strong", inline(x, notes, html5)),
            Inline::Strikeout(x) => wrap("del", inline(x, notes, html5)),
            Inline::Superscript(x) => wrap("sup", inline(x, notes, html5)),
            Inline::Subscript(x) => wrap("sub", inline(x, notes, html5)),
            Inline::SmallCaps(x) => vec![Node::element(
                "span",
                vec![("style".into(), "font-variant:small-caps".into())],
                inline(x, notes, html5),
            )],
            Inline::Quoted(q, x) => {
                let mut c = vec![Node::text(if *q == QuoteType::SingleQuote {
                    "‘"
                } else {
                    "“"
                })];
                c.extend(inline(x, notes, html5));
                c.push(Node::text(if *q == QuoteType::SingleQuote {
                    "’"
                } else {
                    "”"
                }));
                c
            }
            Inline::Code(a, s) => vec![Node::element("code", attrs(a), vec![Node::text(s)])],
            Inline::Math(kind, source) => {
                match crate::math::tex_to_mathml(source, *kind) {
                    Ok(mathml) => vec![Node::Raw(mathml)],
                    // Keep unsupported TeX visible rather than silently dropping an equation.
                    Err(_) => {
                        let (class, delimiters) = if *kind == MathType::DisplayMath {
                            ("math display", "$$")
                        } else {
                            ("math inline", "$")
                        };
                        vec![Node::element(
                            "span",
                            vec![("class".into(), class.into())],
                            vec![Node::text(format!("{delimiters}{source}{delimiters}"))],
                        )]
                    }
                }
            }
            Inline::RawInline(fmt, s) => {
                if fmt.eq_ignore_ascii_case("html")
                    || fmt.eq_ignore_ascii_case("html4")
                    || fmt.eq_ignore_ascii_case("html5")
                {
                    vec![Node::Raw(s.clone())]
                } else {
                    vec![]
                }
            }
            Inline::Link(a, x, t) => {
                let mut at = attrs(a);
                at.push(("href".into(), t.url.clone()));
                if !t.title.is_empty() {
                    at.push(("title".into(), t.title.clone()));
                }
                vec![Node::element("a", at, inline(x, notes, html5))]
            }
            Inline::Image(a, x, t) => {
                let mut at = attrs(a);
                at.push(("src".into(), t.url.clone()));
                at.push(("alt".into(), inline_plain(x)));
                if !t.title.is_empty() {
                    at.push(("title".into(), t.title.clone()));
                }
                vec![Node::void("img", at)]
            }
            Inline::Span(a, x) => vec![Node::element("span", attrs(a), inline(x, notes, html5))],
            Inline::Cite(_, x) => inline(x, notes, html5),
            Inline::Note(blocks) => {
                let n = notes.len() + 1;
                notes.push(blocks.clone());
                let mut attrs = vec![
                    ("href".into(), format!("#fn{n}")),
                    ("class".into(), "footnote-ref".into()),
                    ("id".into(), format!("fnref{n}")),
                ];
                if html5 {
                    attrs.push(("role".into(), "doc-noteref".into()));
                }
                vec![Node::element(
                    "a",
                    attrs,
                    vec![Node::element(
                        "sup",
                        vec![],
                        vec![Node::text(n.to_string())],
                    )],
                )]
            }
        })
        .collect()
}
fn wrap(name: &'static str, children: Vec<Node>) -> Vec<Node> {
    vec![Node::element(name, vec![], children)]
}

fn toc_list(
    entries: &[crate::passes::SectionEntry],
    notes: &mut Vec<Vec<Block>>,
    html5: bool,
) -> Option<Node> {
    if entries.is_empty() {
        return None;
    }
    let mut items = Vec::new();
    let mut index = 0;
    while index < entries.len() {
        let entry = &entries[index];
        let mut end = index + 1;
        while end < entries.len() && entries[end].level > entry.level {
            end += 1;
        }
        let label = if entry.identifier.is_empty() {
            inline(&entry.title, notes, html5)
        } else {
            let mut attrs = vec![("href".into(), format!("#{}", entry.identifier))];
            if !html5 {
                attrs.push(("id".into(), format!("toc-{}", entry.identifier)));
            }
            vec![Node::element(
                "a",
                attrs,
                inline(&entry.title, notes, html5),
            )]
        };
        let mut children = label;
        if let Some(nested) = toc_list(&entries[index + 1..end], notes, html5) {
            children.push(nested);
        }
        items.push(Node::element("li", vec![], children));
        index = end;
    }
    Some(Node::element("ul", vec![], items))
}
fn metadata_plain(value: &MetaValue) -> String {
    match value {
        MetaValue::String(value) => value.clone(),
        MetaValue::Inlines(inlines) => inline_plain(inlines),
        MetaValue::List(values) => values
            .iter()
            .map(metadata_plain)
            .collect::<Vec<_>>()
            .join(", "),
        MetaValue::Bool(value) => value.to_string(),
        MetaValue::Map(_) | MetaValue::Blocks(_) => String::new(),
    }
}
fn inline_plain(v: &[Inline]) -> String {
    let mut s = String::new();
    for i in v {
        match i {
            Inline::Str(x) | Inline::Code(_, x) | Inline::Math(_, x) => s.push_str(x),
            Inline::Space | Inline::SoftBreak => s.push(' '),
            Inline::LineBreak => s.push('\n'),
            Inline::Emph(x)
            | Inline::Underline(x)
            | Inline::Strong(x)
            | Inline::Strikeout(x)
            | Inline::Superscript(x)
            | Inline::Subscript(x)
            | Inline::SmallCaps(x)
            | Inline::Quoted(_, x)
            | Inline::Span(_, x)
            | Inline::Link(_, x, _)
            | Inline::Image(_, x, _)
            | Inline::Cite(_, x) => s.push_str(&inline_plain(x)),
            Inline::Note(_) | Inline::RawInline(_, _) => (),
        }
    }
    s
}
fn blocks(bs: &[Block], notes: &mut Vec<Vec<Block>>, html5: bool) -> Vec<Node> {
    bs.iter()
        .flat_map(|b| match b {
            Block::Plain(x) | Block::Para(x) => wrap("p", inline(x, notes, html5)),
            Block::Header(level, a, x) => {
                let name = match level {
                    1 => "h1",
                    2 => "h2",
                    3 => "h3",
                    4 => "h4",
                    5 => "h5",
                    _ => "h6",
                };
                vec![Node::element(name, attrs(a), inline(x, notes, html5))]
            }
            Block::CodeBlock(a, s) => vec![Node::element(
                "pre",
                attrs(a),
                wrap("code", vec![Node::text(s)]),
            )],
            Block::RawBlock(fmt, s) => {
                if fmt.eq_ignore_ascii_case("html")
                    || fmt.eq_ignore_ascii_case("html4")
                    || fmt.eq_ignore_ascii_case("html5")
                {
                    vec![Node::Raw(s.clone())]
                } else {
                    vec![]
                }
            }
            Block::HorizontalRule => vec![Node::void("hr", vec![])],
            Block::BlockQuote(x) => {
                vec![Node::element("blockquote", vec![], blocks(x, notes, html5))]
            }
            Block::Div(a, x) => vec![Node::element("div", attrs(a), blocks(x, notes, html5))],
            Block::BulletList(items) => vec![Node::element(
                "ul",
                vec![],
                items
                    .iter()
                    .map(|item| Node::element("li", vec![], list_item_blocks(item, notes, html5)))
                    .collect(),
            )],
            Block::OrderedList(_, items) => vec![Node::element(
                "ol",
                vec![],
                items
                    .iter()
                    .map(|item| Node::element("li", vec![], list_item_blocks(item, notes, html5)))
                    .collect(),
            )],
            Block::LineBlock(lines) => vec![Node::element(
                "div",
                vec![("class".into(), "line-block".into())],
                lines
                    .iter()
                    .map(|x| {
                        let mut n = inline(x, notes, html5);
                        n.push(Node::void("br", vec![]));
                        Node::element("p", vec![], n)
                    })
                    .collect(),
            )],
            Block::DefinitionList(items) => vec![Node::element(
                "dl",
                vec![],
                items
                    .iter()
                    .flat_map(|(term, defs)| {
                        let mut v = vec![Node::element("dt", vec![], inline(term, notes, html5))];
                        v.extend(
                            defs.iter()
                                .map(|d| Node::element("dd", vec![], blocks(d, notes, html5))),
                        );
                        v
                    })
                    .collect(),
            )],
            Block::Figure(a, caption, content) => {
                let mut children = blocks(content, notes, html5);
                if !caption.long.is_empty() || caption.short.is_some() {
                    children.push(Node::element(
                        if html5 { "figcaption" } else { "div" },
                        if html5 {
                            vec![]
                        } else {
                            vec![("class".into(), "figcaption".into())]
                        },
                        caption_nodes(caption, notes, html5),
                    ));
                }
                vec![Node::element(
                    if html5 { "figure" } else { "div" },
                    if html5 {
                        attrs(a)
                    } else {
                        let mut at = attrs(a);
                        at.push(("class".into(), "float".into()));
                        at
                    },
                    children,
                )]
            }
            Block::Table(t) => vec![table(t, notes, html5)],
        })
        .collect()
}
fn list_item_blocks(bs: &[Block], notes: &mut Vec<Vec<Block>>, html5: bool) -> Vec<Node> {
    let mut nodes = Vec::new();
    for (index, block) in bs.iter().enumerate() {
        match block {
            Block::Plain(content) => {
                nodes.extend(inline(content, notes, html5));
                if matches!(
                    bs.get(index + 1),
                    Some(Block::BulletList(_) | Block::OrderedList(_, _))
                ) {
                    nodes.push(Node::text(" "));
                }
            }
            _ => nodes.extend(blocks(std::slice::from_ref(block), notes, html5)),
        }
    }
    nodes
}
fn caption_nodes(c: &Caption, n: &mut Vec<Vec<Block>>, h: bool) -> Vec<Node> {
    match c.long.as_slice() {
        [Block::Plain(content)] | [Block::Para(content)] => inline(content, n, h),
        [] => inline(c.short.as_deref().unwrap_or(&[]), n, h),
        _ => blocks(&c.long, n, h),
    }
}
fn table(t: &Table, n: &mut Vec<Vec<Block>>, h: bool) -> Node {
    let mut children = Vec::new();
    if !t.caption.long.is_empty() || t.caption.short.is_some() {
        children.push(Node::element(
            "caption",
            vec![],
            caption_nodes(&t.caption, n, h),
        ));
    }
    let mut head = Vec::new();
    for r in &t.head.rows {
        head.push(row(r, true, n, h, &t.columns));
    }
    if !head.is_empty() {
        children.push(Node::element("thead", vec![], head));
    }
    let mut body = Vec::new();
    for b in &t.bodies {
        for r in b.intermediate_head.iter().chain(&b.body_rows) {
            body.push(row(r, false, n, h, &t.columns));
        }
    }
    if !body.is_empty() {
        children.push(Node::element("tbody", vec![], body));
    }
    if !t.foot.rows.is_empty() {
        children.push(Node::element(
            "tfoot",
            vec![],
            t.foot
                .rows
                .iter()
                .map(|r| row(r, false, n, h, &t.columns))
                .collect(),
        ));
    }
    Node::element("table", attrs(&t.attr), children)
}
fn row(
    r: &folio_core::model::Row,
    header: bool,
    n: &mut Vec<Vec<Block>>,
    h: bool,
    columns: &[folio_core::model::ColumnSpec],
) -> Node {
    Node::element(
        "tr",
        attrs(&r.attr),
        r.cells
            .iter()
            .enumerate()
            .map(|(index, c)| {
                let tag = if header { "th" } else { "td" };
                let mut a = attrs(&c.attr);
                if c.row_span > 1 {
                    a.push(("rowspan".into(), c.row_span.to_string()));
                }
                if c.column_span > 1 {
                    a.push(("colspan".into(), c.column_span.to_string()));
                }
                let alignment = columns
                    .get(index)
                    .map(|column| column.alignment)
                    .filter(|alignment| *alignment != Alignment::Default)
                    .unwrap_or(c.alignment);
                let align = match alignment {
                    Alignment::Default => None,
                    Alignment::Left => Some("left"),
                    Alignment::Right => Some("right"),
                    Alignment::Center => Some("center"),
                };
                if let Some(x) = align {
                    a.push((
                        if h { "style".into() } else { "align".into() },
                        if h {
                            format!("text-align: {x};")
                        } else {
                            x.into()
                        },
                    ));
                }
                let cell_blocks = if c.blocks.len() == 1 {
                    match &c.blocks[0] {
                        Block::Plain(content) | Block::Para(content) => inline(content, n, h),
                        _ => blocks(&c.blocks, n, h),
                    }
                } else {
                    blocks(&c.blocks, n, h)
                };
                Node::element(tag, a, cell_blocks)
            })
            .collect(),
    )
}

pub struct HtmlWriter {
    format: &'static str,
}
impl HtmlWriter {
    pub const fn new(format: &'static str) -> Self {
        Self { format }
    }
}
impl Writer for HtmlWriter {
    fn write(
        &self,
        doc: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let html5 = self.format != "html4";
        let mut notes = Vec::new();
        let nodes = blocks(&doc.blocks, &mut notes, html5);
        for (source, error) in crate::math::conversion_warnings(doc) {
            context.warn(
                DiagnosticCode::MathConversionFallback,
                format!("Could not convert TeX math {source:?}; rendering as TeX"),
                Some(error),
            );
        }
        let mut root = String::new();
        if options.standalone && options.table_of_contents {
            let entries = crate::passes::build_section_outline(doc, false)
                .into_iter()
                .filter(|entry| {
                    usize::try_from(entry.level).is_ok_and(|level| level <= options.toc_depth)
                })
                .collect::<Vec<_>>();
            if let Some(list) = toc_list(&entries, &mut Vec::new(), html5) {
                let toc = if html5 {
                    Node::element(
                        "nav",
                        vec![
                            ("id".into(), "TOC".into()),
                            ("role".into(), "doc-toc".into()),
                        ],
                        vec![list],
                    )
                } else {
                    Node::element("div", vec![("id".into(), "TOC".into())], vec![list])
                };
                toc.serialize(&mut root, html5);
            }
        }
        for node in &nodes {
            node.serialize(&mut root, html5);
        }
        if !notes.is_empty() {
            root.push_str(if html5 {
                "<section id=\"footnotes\" class=\"footnotes footnotes-end-of-document\" role=\"doc-endnotes\"><hr/><ol>"
            } else {
                "<div class=\"footnotes footnotes-end-of-document\"><hr/><ol>"
            });
            for (i, note) in notes.iter().enumerate() {
                root.push_str(&format!("<li id=\"fn{}\">", i + 1));
                let mut note_nodes = blocks(note, &mut Vec::new(), html5);
                let mut back_attrs = vec![
                    ("href".into(), format!("#fnref{}", i + 1)),
                    ("class".into(), "footnote-back".into()),
                ];
                if html5 {
                    back_attrs.push(("role".into(), "doc-backlink".into()));
                }
                let backlink = Node::element("a", back_attrs, vec![Node::text("↩︎")]);
                if let Some(Node::Element {
                    name: "p",
                    children,
                    ..
                }) = note_nodes.last_mut()
                {
                    children.push(backlink);
                } else {
                    note_nodes.push(backlink);
                }
                for node in note_nodes {
                    node.serialize(&mut root, html5);
                }
                root.push_str("</li>");
            }
            root.push_str(if html5 {
                "</ol></section>"
            } else {
                "</ol></div>"
            });
        }
        if !root.is_empty() || !options.standalone {
            root.push('\n');
        }
        let mut out = String::new();
        if options.standalone {
            let title = doc
                .metadata
                .get("title")
                .map(metadata_plain)
                .unwrap_or_default();
            if html5 {
                out.push_str("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>");
                text_escape(&title, &mut out);
                out.push_str("</title></head><body>");
            } else {
                out.push_str("<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=utf-8\" /><title>");
                text_escape(&title, &mut out);
                out.push_str("</title></head><body>");
            }
        }
        out.push_str(&root);
        if options.standalone {
            out.push_str("</body></html>");
        }
        sink.write_main(out.as_bytes())
            .map_err(|e| FormatError::new(self.format, format!("failed writing output: {e}")))
    }
}
