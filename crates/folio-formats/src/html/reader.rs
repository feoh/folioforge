use crate::registry::{FormatError, FormatOptions, Reader};
use ego_tree::NodeRef;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, ListAttributes,
    ListNumberDelimiter, ListNumberStyle, MathType, MetaValue, Row, Table, TableBody, TableFoot,
    TableHead, Target,
};
use folio_core::resource::ConversionContext;
use scraper::{Html, Node};
use std::borrow::Cow;

const MAX_SOURCE_BYTES: usize = 32 * 1024 * 1024;
const MAX_DEPTH: usize = 512;
type DefinitionItem = (Vec<Inline>, Vec<Vec<Block>>);

pub struct HtmlReader;

impl Reader for HtmlReader {
    fn supports_extension(&self, name: &str) -> bool {
        matches!(
            name,
            "auto_identifiers"
                | "ascii_identifiers"
                | "empty_paragraphs"
                | "native_divs"
                | "native_spans"
        )
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(FormatError::new(
                "html",
                format!("input exceeds the {MAX_SOURCE_BYTES} byte limit"),
            ));
        }
        let source = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("html", format!("input is not UTF-8: {error}")))?;
        let tab_stop = options.tab_stop.unwrap_or(4);
        let source = normalize_source(source, tab_stop, options.preserve_tabs)
            .map_err(|message| FormatError::new("html", message))?;
        let source = preserve_pre_leading_line_feed(&source)
            .map_err(|message| FormatError::new("html", message))?;
        let dom = Html::parse_document(&source);
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        let reader = HtmlTreeReader { options };
        reader.read_metadata(&dom, &mut document)?;
        let body = find_element(dom.tree.root(), "body");
        let roots = body
            .as_ref()
            .map(|body| body.children().collect::<Vec<_>>())
            .unwrap_or_else(|| dom.tree.root().children().collect());
        document.blocks = reader.blocks(&roots, 0)?;
        crate::md::media::resolve_embedded_images(&mut document, context, "html")?;
        Ok(document)
    }
}

struct HtmlTreeReader<'a> {
    options: &'a FormatOptions,
}

impl HtmlTreeReader<'_> {
    fn extension(&self, name: &str, default: bool) -> bool {
        self.options
            .extensions
            .iter()
            .rev()
            .find(|extension| extension.name == name)
            .map_or(default, |extension| extension.enabled)
    }

    fn read_metadata(&self, dom: &Html, document: &mut Document) -> Result<(), FormatError> {
        for node in dom.tree.nodes() {
            let Some(element) = node.value().as_element() else {
                continue;
            };
            let name = element.name();
            if name == "title" && !document.metadata.contains_key("title") {
                let inlines = self.inline_children(&node.children().collect::<Vec<_>>(), 0)?;
                if !inlines.is_empty() {
                    document
                        .metadata
                        .insert("title".into(), MetaValue::Inlines(inlines));
                }
            } else if name == "meta" {
                let key = element
                    .attr("name")
                    .or_else(|| element.attr("property"))
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let value = element.attr("content").unwrap_or_default();
                let key = match key.as_str() {
                    "author" | "dc.creator" => "author",
                    "date" | "dc.date" => "date",
                    "description" => "description",
                    "keywords" => "keywords",
                    _ => continue,
                };
                let parsed = if key == "keywords" {
                    MetaValue::List(
                        value
                            .split(',')
                            .map(str::trim)
                            .filter(|part| !part.is_empty())
                            .map(|part| MetaValue::Inlines(text_inlines(part)))
                            .collect(),
                    )
                } else {
                    MetaValue::Inlines(text_inlines(value))
                };
                match document.metadata.get_mut(key) {
                    Some(MetaValue::List(values)) if key == "author" => values.push(parsed),
                    Some(existing) if key == "author" => {
                        let previous = std::mem::replace(existing, MetaValue::List(Vec::new()));
                        *existing = MetaValue::List(vec![previous, parsed]);
                    }
                    Some(_) => {}
                    None => {
                        document.metadata.insert(key.to_owned(), parsed);
                    }
                }
            }
        }
        Ok(())
    }

    fn blocks(&self, nodes: &[NodeRef<'_, Node>], depth: usize) -> Result<Vec<Block>, FormatError> {
        self.check_depth(depth)?;
        let mut blocks = Vec::new();
        let mut plain_pres = Vec::new();
        for node in nodes {
            let Some(element) = node.value().as_element() else {
                continue;
            };
            let name = element.name();
            let children = node.children().collect::<Vec<_>>();
            match name {
                "html" | "body" | "head" | "title" | "meta" | "link" | "style" | "script" => {}
                "p" => {
                    let content = self.inline_children(&children, depth + 1)?;
                    if !content.is_empty() || self.extension("empty_paragraphs", false) {
                        blocks.push(Block::Para(content));
                    }
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    let level = name[1..].parse::<i64>().unwrap_or(6);
                    let mut attr = html_attr(element);
                    if attr.identifier.is_empty() && self.extension("auto_identifiers", true) {
                        let text = inline_text(&self.inline_children(&children, depth + 1)?);
                        attr.identifier =
                            identifier(&text, self.extension("ascii_identifiers", false));
                    }
                    blocks.push(Block::Header(
                        level,
                        attr,
                        self.inline_children(&children, depth + 1)?,
                    ));
                }
                "pre" => {
                    if let Some(block) = pre_code_block(element, &children) {
                        blocks.push(block);
                    } else {
                        let content =
                            self.inline_children_with_spacing(&children, depth + 1, true)?;
                        if !content.is_empty() {
                            plain_pres.push(blocks.len());
                            blocks.push(Block::Plain(content));
                        }
                    }
                }
                "blockquote" => blocks.push(Block::BlockQuote(self.blocks(&children, depth + 1)?)),
                "ul" => blocks.push(Block::BulletList(self.list_items(&children, depth + 1)?)),
                "ol" => {
                    let items = self.list_items(&children, depth + 1)?;
                    let start = element
                        .attr("start")
                        .and_then(|value| value.parse::<i64>().ok())
                        .unwrap_or(1);
                    let style = match element.attr("type") {
                        Some("a") => ListNumberStyle::LowerAlpha,
                        Some("A") => ListNumberStyle::UpperAlpha,
                        Some("i") => ListNumberStyle::LowerRoman,
                        Some("I") => ListNumberStyle::UpperRoman,
                        _ => ListNumberStyle::DefaultStyle,
                    };
                    blocks.push(Block::OrderedList(
                        ListAttributes {
                            start,
                            style,
                            delimiter: ListNumberDelimiter::DefaultDelim,
                        },
                        items,
                    ));
                }
                "dl" => blocks.push(Block::DefinitionList(
                    self.definition_items(&children, depth + 1)?,
                )),
                "img" => blocks.push(Block::Plain(vec![Inline::Image(
                    image_attr(element),
                    text_inlines(element.attr("alt").unwrap_or_default()),
                    Target {
                        url: element.attr("src").unwrap_or_default().to_owned(),
                        title: element.attr("title").unwrap_or_default().to_owned(),
                    },
                )])),
                "hr" => blocks.push(Block::HorizontalRule),
                "figure" => blocks.push(self.figure(element, &children, depth + 1)?),
                "table" => blocks.push(Block::Table(Box::new(self.table(
                    element,
                    &children,
                    depth + 1,
                )?))),
                "div" | "section" | "article" | "aside" | "main" | "nav" | "header" | "footer" => {
                    let inner = self.blocks(&children, depth + 1)?;
                    if self.extension("native_divs", true) {
                        blocks.push(Block::Div(html_attr(element), inner));
                    } else {
                        blocks.extend(inner);
                    }
                }
                _ => {
                    // Unknown HTML wrappers are not retained as raw markup by default;
                    // preserve their semantic descendants rather than discarding content.
                    blocks.extend(self.blocks(&children, depth + 1)?);
                }
            }
        }
        // Bare preformatted text is a Plain in a plain-only sequence, but
        // Pandoc promotes it in a sequence with paragraph-level blocks.
        if !plain_pres.is_empty()
            && blocks.iter().any(|block| {
                matches!(
                    block,
                    Block::Para(_)
                        | Block::CodeBlock(..)
                        | Block::Header(..)
                        | Block::BlockQuote(_)
                        | Block::BulletList(_)
                        | Block::OrderedList(..)
                )
            })
        {
            for index in plain_pres {
                if let Block::Plain(content) = &mut blocks[index] {
                    blocks[index] = Block::Para(std::mem::take(content));
                }
            }
        }
        Ok(blocks)
    }

    fn inline_children(
        &self,
        nodes: &[NodeRef<'_, Node>],
        depth: usize,
    ) -> Result<Vec<Inline>, FormatError> {
        self.inline_children_with_spacing(nodes, depth, false)
    }

    fn inline_children_with_spacing(
        &self,
        nodes: &[NodeRef<'_, Node>],
        depth: usize,
        preformatted: bool,
    ) -> Result<Vec<Inline>, FormatError> {
        self.check_depth(depth)?;
        let mut result = Vec::new();
        let mut pending_space = false;
        for node in nodes {
            if let Some(text) = node.value().as_text() {
                if preformatted {
                    for (index, line) in text.text.split('\n').enumerate() {
                        if index > 0 {
                            result.push(Inline::LineBreak);
                        }
                        if !line.is_empty() {
                            push_inline(&mut result, Inline::Str(line.replace(' ', "\u{00a0}")));
                        }
                    }
                    continue;
                }
                if text
                    .text
                    .chars()
                    .next()
                    .is_some_and(|character| character.is_ascii_whitespace())
                {
                    pending_space = !result.is_empty();
                }
                for (index, token) in text.text.split_ascii_whitespace().enumerate() {
                    if !result.is_empty() && (pending_space || index > 0) {
                        push_inline(&mut result, Inline::Space);
                    }
                    push_inline(&mut result, Inline::Str(token.to_owned()));
                    pending_space = false;
                }
                if text
                    .text
                    .chars()
                    .last()
                    .is_some_and(|character| character.is_ascii_whitespace())
                {
                    pending_space = !result.is_empty();
                }
                continue;
            }
            let Some(element) = node.value().as_element() else {
                continue;
            };
            let name = element.name();
            let children = node.children().collect::<Vec<_>>();
            let inline_children =
                || self.inline_children_with_spacing(&children, depth + 1, preformatted);
            let nested = match name {
                "math" => {
                    let kind = if element.attr("display") == Some("block") {
                        MathType::DisplayMath
                    } else {
                        MathType::InlineMath
                    };
                    match math_annotation(*node).or_else(|| mathml_to_tex(*node)) {
                        Some(source) => vec![Inline::Math(kind, source)],
                        None => text_inlines(&text_content(&children)),
                    }
                }
                "br" => vec![Inline::LineBreak],
                "img" => {
                    let alt = element.attr("alt").unwrap_or_default();
                    let title = element.attr("title").unwrap_or_default();
                    vec![Inline::Image(
                        image_attr(element),
                        text_inlines(alt),
                        Target {
                            url: element.attr("src").unwrap_or_default().to_owned(),
                            title: title.to_owned(),
                        },
                    )]
                }
                "em" | "i" | "cite" | "dfn" => vec![Inline::Emph(inline_children()?)],
                "strong" | "b" => vec![Inline::Strong(inline_children()?)],
                "u" => vec![Inline::Underline(inline_children()?)],
                "s" | "strike" | "del" => vec![Inline::Strikeout(inline_children()?)],
                "sup" => vec![Inline::Superscript(inline_children()?)],
                "sub" => vec![Inline::Subscript(inline_children()?)],
                "code" | "tt" | "kbd" | "samp" => {
                    vec![Inline::Code(html_attr(element), text_content(&children))]
                }
                "a" if element.attr("href").is_some() => vec![Inline::Link(
                    link_attr(element),
                    inline_children()?,
                    Target {
                        url: element.attr("href").unwrap_or_default().to_owned(),
                        title: element.attr("title").unwrap_or_default().to_owned(),
                    },
                )],
                "span" if self.extension("native_spans", true) && has_attributes(element) => {
                    vec![Inline::Span(html_attr(element), inline_children()?)]
                }
                "script" | "style" | "iframe" | "object" | "embed" => Vec::new(),
                _ => inline_children()?,
            };
            if !result.is_empty() && pending_space && !nested.is_empty() {
                push_inline(&mut result, Inline::Space);
            }
            result.extend(nested);
            pending_space = false;
        }
        while matches!(result.first(), Some(Inline::Space)) {
            result.remove(0);
        }
        while matches!(result.last(), Some(Inline::Space)) {
            result.pop();
        }
        Ok(result)
    }

    fn list_items(
        &self,
        nodes: &[NodeRef<'_, Node>],
        depth: usize,
    ) -> Result<Vec<Vec<Block>>, FormatError> {
        let mut items = Vec::new();
        for node in nodes {
            if node
                .value()
                .as_element()
                .is_some_and(|element| element.name() == "li")
            {
                let content = self.blocks(&node.children().collect::<Vec<_>>(), depth + 1)?;
                let attr = node
                    .value()
                    .as_element()
                    .map(html_attr)
                    .unwrap_or_else(Attr::empty);
                items.push(if attr.identifier.is_empty() {
                    content
                } else {
                    vec![Block::Div(attr, content)]
                });
            }
        }
        Ok(items)
    }

    fn definition_items(
        &self,
        nodes: &[NodeRef<'_, Node>],
        depth: usize,
    ) -> Result<Vec<DefinitionItem>, FormatError> {
        let mut definitions = Vec::new();
        let mut term: Option<Vec<Inline>> = None;
        let mut values = Vec::new();
        for node in nodes {
            let Some(element) = node.value().as_element() else {
                continue;
            };
            let children = node.children().collect::<Vec<_>>();
            match element.name() {
                "dt" => {
                    if let Some(previous) =
                        term.replace(self.inline_children(&children, depth + 1)?)
                    {
                        definitions.push((previous, std::mem::take(&mut values)));
                    }
                }
                "dd" => values.push(self.blocks(&children, depth + 1)?),
                _ => {}
            }
        }
        if let Some(term) = term {
            definitions.push((term, values));
        }
        Ok(definitions)
    }

    fn figure(
        &self,
        element: &scraper::node::Element,
        children: &[NodeRef<'_, Node>],
        depth: usize,
    ) -> Result<Block, FormatError> {
        let mut content = Vec::new();
        let mut caption = Caption {
            short: None,
            long: Vec::new(),
        };
        for node in children {
            if node
                .value()
                .as_element()
                .is_some_and(|child| child.name() == "figcaption")
            {
                let caption_nodes = node.children().collect::<Vec<_>>();
                caption.long = self.blocks(&caption_nodes, depth + 1)?;
                if caption.long.is_empty() {
                    caption
                        .long
                        .push(Block::Plain(text_inlines(&text_content(&caption_nodes))));
                }
            } else {
                content.extend(self.blocks(std::slice::from_ref(node), depth + 1)?);
            }
        }
        Ok(Block::Figure(html_attr(element), caption, content))
    }

    fn table(
        &self,
        element: &scraper::node::Element,
        children: &[NodeRef<'_, Node>],
        depth: usize,
    ) -> Result<Table, FormatError> {
        self.check_depth(depth)?;
        let mut caption = Caption {
            short: None,
            long: Vec::new(),
        };
        let mut head_rows = Vec::new();
        let mut body_rows = Vec::new();
        let mut foot_rows = Vec::new();
        let mut all_rows = Vec::new();
        for child in children {
            let Some(section) = child.value().as_element() else {
                continue;
            };
            let section_rows = table_rows(child, depth + 1, self)?;
            match section.name() {
                "caption" => {
                    caption.long = self.blocks(&child.children().collect::<Vec<_>>(), depth + 1)?;
                    if caption.long.is_empty() {
                        caption.long.push(Block::Plain(text_inlines(&text_content(
                            &child.children().collect::<Vec<_>>(),
                        ))));
                    }
                }
                "thead" => head_rows.extend(section_rows),
                "tfoot" => foot_rows.extend(section_rows),
                "tbody" => body_rows.extend(section_rows),
                "tr" => all_rows.extend(section_rows),
                _ => {}
            }
        }
        if head_rows.is_empty() && body_rows.is_empty() && foot_rows.is_empty() {
            body_rows = all_rows;
        }
        let width = head_rows
            .iter()
            .chain(&body_rows)
            .chain(&foot_rows)
            .map(|row: &Row| row.cells.iter().map(|cell| cell.column_span as usize).sum())
            .max()
            .unwrap_or(0);
        let columns = (0..width)
            .map(|_| ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            })
            .collect();
        let table_body = TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows,
        };
        Ok(Table {
            attr: html_attr(element),
            caption,
            columns,
            head: TableHead {
                attr: Attr::empty(),
                rows: head_rows,
            },
            bodies: if table_body.body_rows.is_empty() {
                Vec::new()
            } else {
                vec![table_body]
            },
            foot: TableFoot {
                attr: Attr::empty(),
                rows: foot_rows,
            },
        })
    }

    fn table_row(&self, node: &NodeRef<'_, Node>, depth: usize) -> Result<Row, FormatError> {
        let attr = node
            .value()
            .as_element()
            .map(html_attr)
            .unwrap_or_else(Attr::empty);
        let mut cells = Vec::new();
        for child in node.children() {
            let Some(element) = child.value().as_element() else {
                continue;
            };
            if !matches!(element.name(), "td" | "th") {
                continue;
            }
            let cell_children = child.children().collect::<Vec<_>>();
            let mut blocks = self.blocks(&cell_children, depth + 1)?;
            if blocks.is_empty() {
                blocks.push(Block::Plain(
                    self.inline_children(&cell_children, depth + 1)?,
                ));
            }
            let alignment = match element.attr("align") {
                Some("left") => Alignment::Left,
                Some("center") => Alignment::Center,
                Some("right") => Alignment::Right,
                _ => Alignment::Default,
            };
            cells.push(Cell {
                attr: cell_attr(element),
                alignment,
                row_span: element
                    .attr("rowspan")
                    .and_then(|value| value.parse::<i64>().ok())
                    .filter(|span| *span > 0)
                    .unwrap_or(1),
                column_span: element
                    .attr("colspan")
                    .and_then(|value| value.parse::<i64>().ok())
                    .filter(|span| *span > 0)
                    .unwrap_or(1),
                blocks,
            });
        }
        Ok(Row { attr, cells })
    }

    fn check_depth(&self, depth: usize) -> Result<(), FormatError> {
        if depth > MAX_DEPTH {
            Err(FormatError::new(
                "html",
                format!("HTML tree exceeds the maximum nesting depth of {MAX_DEPTH}"),
            ))
        } else {
            Ok(())
        }
    }
}

fn table_rows(
    parent: &NodeRef<'_, Node>,
    depth: usize,
    reader: &HtmlTreeReader<'_>,
) -> Result<Vec<Row>, FormatError> {
    let mut rows = Vec::new();
    for child in parent.children() {
        if child
            .value()
            .as_element()
            .is_some_and(|element| element.name() == "tr")
        {
            rows.push(reader.table_row(&child, depth + 1)?);
        } else if child
            .value()
            .as_element()
            .is_some_and(|element| matches!(element.name(), "thead" | "tbody" | "tfoot"))
        {
            rows.extend(table_rows(&child, depth + 1, reader)?);
        }
    }
    Ok(rows)
}

fn find_element<'a>(node: NodeRef<'a, Node>, name: &str) -> Option<NodeRef<'a, Node>> {
    for child in node.children() {
        if child
            .value()
            .as_element()
            .is_some_and(|element| element.name() == name)
        {
            return Some(child);
        }
        if let Some(found) = find_element(child, name) {
            return Some(found);
        }
    }
    None
}

fn has_attributes(element: &scraper::node::Element) -> bool {
    !element.attrs.is_empty()
}

fn link_attr(element: &scraper::node::Element) -> Attr {
    let mut attr = html_attr(element);
    attr.key_values
        .retain(|(name, _)| !matches!(name.as_str(), "href" | "title"));
    attr
}

fn cell_attr(element: &scraper::node::Element) -> Attr {
    let mut attr = html_attr(element);
    attr.key_values
        .retain(|(name, _)| !matches!(name.as_str(), "align" | "rowspan" | "colspan"));
    attr
}

fn image_attr(element: &scraper::node::Element) -> Attr {
    let mut attr = html_attr(element);
    attr.key_values
        .retain(|(name, _)| !matches!(name.as_str(), "src" | "alt" | "title"));
    attr
}

fn html_attr(element: &scraper::node::Element) -> Attr {
    let mut attr = Attr::empty();
    for (name, value) in &element.attrs {
        let name = name.local.as_ref();
        let value = value.to_string();
        match name {
            "id" => attr.identifier = value,
            "class" => attr.classes = value.split_ascii_whitespace().map(str::to_owned).collect(),
            _ => attr
                .key_values
                .push((name.strip_prefix("data-").unwrap_or(name).to_owned(), value)),
        }
    }
    attr
}

fn mathml_to_tex(node: NodeRef<'_, Node>) -> Option<String> {
    let element = node.value().as_element()?;
    let children = node.children().collect::<Vec<_>>();
    let child_tex = || mathml_children_to_tex(&children).map(|parts| parts.concat());
    match element.name() {
        "math" | "mrow" | "semantics" | "mstyle" => child_tex(),
        "mi" | "mn" | "mo" => Some(text_content(&children)),
        "mtext" => Some(format!(
            "\\text{{{}}}",
            tex_escape_text(&text_content(&children))
        )),
        "mfrac" => {
            let parts = mathml_children_to_tex(&children)?;
            Some(format!("\\frac{{{}}}{{{}}}", parts.first()?, parts.get(1)?))
        }
        "msup" | "msub" => {
            let parts = mathml_children_to_tex(&children)?;
            let (base, script) = (parts.first()?, parts.get(1)?);
            let operator = if element.name() == "msup" { '^' } else { '_' };
            Some(format!("{{{base}}}{operator}{{{script}}}"))
        }
        "msubsup" => {
            let parts = mathml_children_to_tex(&children)?;
            Some(format!(
                "{{{}}}_{{{}}}^{{{}}}",
                parts.first()?,
                parts.get(1)?,
                parts.get(2)?
            ))
        }
        "msqrt" => Some(format!("\\sqrt{{{}}}", child_tex()?)),
        "mroot" => {
            let parts = mathml_children_to_tex(&children)?;
            Some(format!("\\sqrt[{}]{{{}}}", parts.first()?, parts.get(1)?))
        }
        "mtable" => {
            let mut rows = Vec::new();
            for row in &children {
                let Some(row_element) = row.value().as_element() else {
                    if row
                        .value()
                        .as_text()
                        .is_some_and(|text| text.trim().is_empty())
                    {
                        continue;
                    }
                    return None;
                };
                if row_element.name() != "mtr" {
                    return None;
                }
                let mut cells = Vec::new();
                for cell in row.children() {
                    let Some(cell_element) = cell.value().as_element() else {
                        if cell
                            .value()
                            .as_text()
                            .is_some_and(|text| text.trim().is_empty())
                        {
                            continue;
                        }
                        return None;
                    };
                    if cell_element.name() != "mtd" {
                        return None;
                    }
                    let cell_children = cell.children().collect::<Vec<_>>();
                    cells.push(mathml_children_to_tex(&cell_children)?.concat());
                }
                rows.push(cells.join("&"));
            }
            Some(format!(
                "\\begin{{matrix}}{}\\end{{matrix}}",
                rows.join(r"\\")
            ))
        }
        "mfenced" => {
            let open = element.attr("open").unwrap_or("(");
            let close = element.attr("close").unwrap_or(")");
            Some(format!("\\left{open}{}\\right{close}", child_tex()?))
        }
        "annotation" => Some(String::new()),
        _ => None,
    }
}

fn mathml_children_to_tex(children: &[NodeRef<'_, Node>]) -> Option<Vec<String>> {
    children
        .iter()
        .filter_map(|child| {
            if let Some(text) = child.value().as_text() {
                (!text.trim().is_empty()).then_some(None)
            } else if child.value().as_element().is_some() {
                Some(mathml_to_tex(*child))
            } else {
                None
            }
        })
        .collect()
}

fn tex_escape_text(text: &str) -> String {
    let mut escaped = String::new();
    for character in text.chars() {
        if matches!(character, '\\' | '{' | '}' | '_' | '%' | '#' | '$' | '&') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn math_annotation(node: NodeRef<'_, Node>) -> Option<String> {
    for child in node.children() {
        if let Some(element) = child.value().as_element() {
            if element.name() == "annotation"
                && element.attr("encoding") == Some("application/x-tex")
            {
                return Some(text_content(&child.children().collect::<Vec<_>>()));
            }
        }
        if let Some(source) = math_annotation(child) {
            return Some(source);
        }
    }
    None
}

fn normalize_source(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<Cow<'_, str>, String> {
    if tab_stop == 0 {
        return Err("tab stop must be greater than zero".into());
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    if !source.contains('\r') && (preserve_tabs || !source.contains('\t')) {
        return Ok(Cow::Borrowed(source));
    }
    let mut normalized = String::with_capacity(source.len());
    let mut column = 0usize;
    for ch in source.chars() {
        let additional = match ch {
            '\r' => 0,
            '\t' if !preserve_tabs => tab_stop - column % tab_stop,
            _ => ch.len_utf8(),
        };
        if normalized.len().saturating_add(additional) > MAX_SOURCE_BYTES {
            return Err(format!(
                "normalized input exceeds the {MAX_SOURCE_BYTES} byte limit"
            ));
        }
        match ch {
            '\r' => {}
            '\n' => {
                normalized.push(ch);
                column = 0;
            }
            '\t' if !preserve_tabs => {
                // Pandoc expands literal tabs before HTML tokenization, so
                // the column includes markup and character references.
                normalized.extend(std::iter::repeat_n(' ', additional));
                column = column.saturating_add(additional);
            }
            _ => {
                normalized.push(ch);
                column = column.saturating_add(1);
            }
        }
    }
    Ok(Cow::Owned(normalized))
}

fn preserve_pre_leading_line_feed(source: &str) -> Result<Cow<'_, str>, String> {
    let bytes = source.as_bytes();
    let mut replacements = Vec::new();
    let mut cursor = 0;
    while let Some(relative) = source[cursor..].find('<') {
        let open = cursor + relative;
        if bytes.get(open..open + 4) == Some(b"<!--") {
            cursor = source[open + 4..]
                .find("-->")
                .map_or(source.len(), |end| open + 4 + end + 3);
            continue;
        }
        let name_start = open + 1;
        if bytes.get(name_start) == Some(&b'/') {
            cursor = name_start + 1;
            continue;
        }
        if bytes.get(name_start).is_some_and(u8::is_ascii_whitespace) {
            cursor = name_start + 1;
            continue;
        }
        let name_end = source[name_start..]
            .find(|character: char| !character.is_ascii_alphanumeric())
            .map_or(source.len(), |end| name_start + end);
        if !source[name_start..name_end].eq_ignore_ascii_case("pre") {
            cursor = name_end.max(open + 1);
            continue;
        }
        let mut quote = None;
        let mut tag_end = None;
        for (offset, byte) in bytes.iter().enumerate().skip(name_end) {
            match (quote, *byte) {
                (Some(current), byte) if current == byte => quote = None,
                (None, b'\'' | b'"') => quote = Some(*byte),
                (None, b'>') => {
                    tag_end = Some(offset);
                    break;
                }
                _ => {}
            }
        }
        let Some(tag_end) = tag_end else {
            break;
        };
        let boundary_ok = bytes
            .get(name_end)
            .is_none_or(|byte| byte.is_ascii_whitespace() || matches!(byte, b'/' | b'>'));
        let after_line_feed = tag_end + 2;
        let starts_code_child = source
            .get(after_line_feed..)
            .and_then(|remaining| remaining.get(..5))
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("<code"));
        if boundary_ok && bytes.get(tag_end + 1) == Some(&b'\n') && !starts_code_child {
            replacements.push(tag_end + 1);
            cursor = after_line_feed;
        } else {
            cursor = tag_end + 1;
        }
    }
    if replacements.is_empty() {
        return Ok(Cow::Borrowed(source));
    }
    let normalized_len = source
        .len()
        .saturating_add(replacements.len().saturating_mul(3));
    if normalized_len > MAX_SOURCE_BYTES {
        return Err(format!(
            "normalized input exceeds the {MAX_SOURCE_BYTES} byte limit"
        ));
    }
    let mut normalized = String::with_capacity(normalized_len);
    let mut previous = 0;
    for index in replacements {
        normalized.push_str(&source[previous..index]);
        normalized.push_str("<br>");
        previous = index + 1;
    }
    normalized.push_str(&source[previous..]);
    Ok(Cow::Owned(normalized))
}

fn pre_code_block(
    element: &scraper::node::Element,
    children: &[NodeRef<'_, Node>],
) -> Option<Block> {
    let code = children.first()?.value().as_element()?;
    if code.name() != "code" {
        return None;
    }
    let mut attr = html_attr(element);
    let inner = html_attr(code);
    if attr.identifier.is_empty() {
        attr.identifier = inner.identifier;
    }
    if attr.classes.is_empty() {
        attr.classes = inner.classes;
    }
    for class in &mut attr.classes {
        if let Some(language) = class.strip_prefix("language-") {
            *class = language.to_owned();
        }
    }
    attr.key_values.extend(inner.key_values);
    let mut text = text_content(children);
    if text.ends_with('\n') {
        text.pop();
    }
    Some(Block::CodeBlock(attr, text))
}

fn text_content(nodes: &[NodeRef<'_, Node>]) -> String {
    nodes
        .iter()
        .flat_map(|node| node.descendants())
        .filter_map(|node| node.value().as_text().map(|text| text.text.as_ref()))
        .collect()
}

fn text_inlines(text: &str) -> Vec<Inline> {
    let mut inlines = Vec::new();
    for (index, token) in text.split_ascii_whitespace().enumerate() {
        if index > 0 {
            inlines.push(Inline::Space);
        }
        inlines.push(Inline::Str(token.to_owned()));
    }
    inlines
}

fn inline_text(inlines: &[Inline]) -> String {
    let mut text = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(value) | Inline::Code(_, value) | Inline::Math(_, value) => {
                text.push_str(value)
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => text.push(' '),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _) => text.push_str(&inline_text(children)),
            Inline::Cite(_, children) => text.push_str(&inline_text(children)),
            Inline::Note(_) | Inline::RawInline(_, _) => {}
        }
    }
    text
}

fn push_inline(inlines: &mut Vec<Inline>, inline: Inline) {
    match inline {
        Inline::Str(value) => {
            if let Some(Inline::Str(previous)) = inlines.last_mut() {
                previous.push_str(&value);
            } else {
                inlines.push(Inline::Str(value));
            }
        }
        other => inlines.push(other),
    }
}

fn identifier(text: &str, ascii_only: bool) -> String {
    let mut result = String::new();
    let mut separator = false;
    for character in text.chars().flat_map(char::to_lowercase) {
        if character.is_alphanumeric() && (!ascii_only || character.is_ascii()) {
            if separator && !result.is_empty() {
                result.push('-');
            }
            separator = false;
            result.push(character);
        } else if character.is_whitespace() || character == '-' {
            separator = true;
        }
    }
    result
}
