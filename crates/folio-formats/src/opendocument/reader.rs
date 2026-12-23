//! Maps OpenDocument text (`.odt` packages and flat `.fodt` XML) to the model.
use super::{
    fail,
    styles::{Baseline, ListLevel, Styles, TextProps, VerticalPosition},
    xml::{self, Content, Node, Ns},
};
use crate::extensions::Extensions;
use crate::{
    package::{NodeBudget, Package, PackageLimits},
    registry::{FormatError, FormatOptions, Reader},
    texmath::{MathmlNode, mathml_to_tex},
    writer::{InlineEvent, InlineStart, walk_document_inlines},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use folio_core::{
    model::*,
    resource::{ConversionContext, ResolvedResource},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Cursor,
};

/// Memory, in approximate bytes, that repeat counts, spans and row padding may
/// add to a document beyond what its source spells out.
const EXPANSION_BUDGET: usize = 64 * 1024 * 1024;
const CELL_COST: usize = 256;
const COLUMN_COST: usize = 32;
const INLINE_COST: usize = 64;

/// What is left of the document's [`EXPANSION_BUDGET`].
struct Budget {
    remaining: usize,
    exhausted: bool,
}

impl Budget {
    /// Pay for up to `wanted` units and return how many the budget covers.
    fn afford(&mut self, wanted: usize, unit_cost: usize) -> usize {
        let granted = wanted.min(self.remaining / unit_cost.max(1));
        self.remaining -= granted * unit_cost;
        self.exhausted |= granted < wanted;
        granted
    }
}

/// Approximate size of what an element turns into, before any repetition.
fn source_cost(node: &Node) -> usize {
    node.content
        .iter()
        .map(|part| match part {
            Content::Text(text) => INLINE_COST + text.len(),
            Content::Element(child) => source_cost(child),
        })
        .fold(CELL_COST, usize::saturating_add)
}

/// Inline elements whose content is kept without any markup of their own.
const TRANSPARENT_FIELDS: &[&str] = &[
    "author-initials",
    "author-name",
    "chapter",
    "character-count",
    "creation-date",
    "creation-time",
    "creator",
    "database-display",
    "database-name",
    "database-row-number",
    "date",
    "description",
    "editing-cycles",
    "editing-duration",
    "expression",
    "file-name",
    "image-count",
    "initial-creator",
    "keywords",
    "meta",
    "meta-field",
    "modification-date",
    "modification-time",
    "note-ref",
    "object-count",
    "page-continuation",
    "page-count",
    "page-number",
    "page-variable-get",
    "paragraph-count",
    "placeholder",
    "print-date",
    "print-time",
    "printed-by",
    "sender-city",
    "sender-company",
    "sender-country",
    "sender-email",
    "sender-fax",
    "sender-firstname",
    "sender-initials",
    "sender-lastname",
    "sender-phone-private",
    "sender-phone-work",
    "sender-position",
    "sender-postal-code",
    "sender-state-or-province",
    "sender-street",
    "sender-title",
    "sequence",
    "sequence-ref",
    "sheet-name",
    "subject",
    "table-count",
    "template-name",
    "text-input",
    "time",
    "title",
    "user-defined",
    "user-field-get",
    "user-field-input",
    "variable-get",
    "variable-input",
    "variable-set",
    "word-count",
];

#[derive(Clone, Copy, Debug, Default)]
pub struct OpenDocumentReader;

impl Reader for OpenDocumentReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let mut styles = Styles::default();
        let mut has_styles = false;
        let mut objects = HashMap::new();
        let mut package_media = HashMap::new();
        let allowance = context.node_allowance();
        let mut nodes = NodeBudget::new(allowance.for_text());
        let is_package = source.starts_with(b"PK");
        let root = if is_package {
            let limits = PackageLimits::for_archive(context, source.len());
            let mut package = Package::open(Cursor::new(source), limits)
                .map_err(|error| fail(error.to_string()))?;
            if !package.contains("content.xml") {
                return Err(fail("Could not find content.xml"));
            }
            if !package.contains("styles.xml") {
                return Err(fail("Could not find styles.xml"));
            }
            let mut member = |name: &str| {
                let bytes = package
                    .read(name)
                    .map_err(|error| fail(format!("read {name}: {error}")))?;
                nodes.raise(allowance.for_package(package.total_read()));
                xml::parse(&bytes, &mut nodes)
                    .map_err(|error| fail(format!("Invalid XML in '{name}': {error}")))
            };
            let content = member("content.xml")?;
            has_styles |= styles.collect(&member("styles.xml")?);
            context.allow_document_nodes(allowance.for_package(package.total_read()));
            read_embedded_formulas(&content, &mut package, &mut objects, &mut nodes);
            register_package_images(
                &content,
                &mut package,
                context,
                &mut package_media,
                &mut nodes,
            )?;
            content
        } else {
            let mut root = xml::parse(source, &mut nodes).map_err(fail)?;
            if let Some(body) = office_text_mut(&mut root) {
                register_flat_images(body, context, &mut package_media)?;
            }
            root
        };
        has_styles |= styles.collect(&root);
        let content = office_text(&root)
            .ok_or_else(|| fail("missing office:body/office:text content subtree"))?;
        if !has_styles {
            return Err(fail("Could not read styles"));
        }
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        let mut text = TextReader::new(&styles, &objects);
        text.keeps_styles = Extensions::of_reader("odt", options)?.has("styles");
        document.blocks = text.blocks(content);
        if text.budget.exhausted {
            context.warn(
                DiagnosticCode::NodeLimitExceeded,
                "repeated or spanned content exceeds the expansion limit and was cut short",
                None,
            );
        }
        attach_media(&mut document, context, &package_media, is_package);
        Ok(document)
    }
}

fn office_text(root: &Node) -> Option<&Node> {
    (root.ns == Ns::Office && matches!(root.name.as_str(), "document-content" | "document"))
        .then(|| root.child(Ns::Office, "body")?.child(Ns::Office, "text"))
        .flatten()
}

fn office_text_mut(root: &mut Node) -> Option<&mut Node> {
    root.child_mut(Ns::Office, "body")?
        .child_mut(Ns::Office, "text")
}

fn visit_elements<'a>(node: &'a Node, visitor: &mut impl FnMut(&'a Node)) {
    visitor(node);
    for child in node.elements() {
        visit_elements(child, visitor);
    }
}

type SourcePackage<'a> = Package<Cursor<&'a [u8]>>;

/// Load the formula objects the text refers to. An object that is missing or is
/// not a formula is left out, so that its replacement image is used instead.
fn read_embedded_formulas(
    content: &Node,
    package: &mut SourcePackage<'_>,
    objects: &mut HashMap<String, String>,
    nodes: &mut NodeBudget,
) {
    let mut hrefs = Vec::new();
    visit_elements(content, &mut |node| {
        if node.is(Ns::Draw, "object") {
            hrefs.extend(node.attr(Ns::Xlink, "href").map(str::to_owned));
        }
    });
    for href in hrefs {
        let path = href.trim_start_matches("./").trim_end_matches('/');
        let formula = package
            .read(&format!("{path}/content.xml"))
            .ok()
            .and_then(|bytes| xml::parse(&bytes, nodes).ok())
            .filter(|root| root.is(Ns::Math, "math"))
            .and_then(|root| formula_tex(&root));
        if let Some(tex) = formula {
            objects.insert(href, tex);
        }
    }
}

fn formula_tex(math: &Node) -> Option<String> {
    fn convert(node: &Node) -> MathmlNode {
        MathmlNode {
            name: node.name.clone(),
            attributes: node
                .attributes()
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
            text: node
                .content
                .iter()
                .filter_map(|part| match part {
                    Content::Text(text) => Some(text.as_str()),
                    Content::Element(_) => None,
                })
                .collect(),
            children: node.elements().map(convert).collect(),
        }
    }
    mathml_to_tex(&convert(math)).ok()
}

fn register_package_images(
    content: &Node,
    package: &mut SourcePackage<'_>,
    context: &mut ConversionContext,
    media: &mut HashMap<String, MediaAsset>,
    nodes: &mut NodeBudget,
) -> Result<(), FormatError> {
    let media_types = if package.contains("META-INF/manifest.xml") {
        let bytes = package
            .read("META-INF/manifest.xml")
            .map_err(|error| fail(error.to_string()))?;
        manifest_media_types(&xml::parse(&bytes, nodes).map_err(fail)?)?
    } else {
        BTreeMap::new()
    };
    let mut paths = Vec::new();
    visit_elements(content, &mut |node| {
        if node.is(Ns::Draw, "image") {
            paths.extend(node.attr(Ns::Xlink, "href"));
        }
    });
    for path in paths {
        if media.contains_key(path) || !is_package_path(path) || !package.contains(path) {
            continue;
        }
        let bytes = package
            .read(path)
            .map_err(|error| fail(error.to_string()))?;
        let media_type = media_types
            .get(path)
            .filter(|media_type| !media_type.is_empty())
            .cloned()
            .or_else(|| sniff_image(&bytes).map(|(_, media_type)| media_type.to_owned()));
        let asset = context
            .register_internal(path.to_owned(), media_type, bytes)
            .map_err(|error| fail(error.to_string()))?;
        media.insert(path.to_owned(), asset);
    }
    Ok(())
}

fn manifest_media_types(manifest: &Node) -> Result<BTreeMap<String, String>, FormatError> {
    let mut entries = BTreeMap::new();
    for entry in manifest.children_named(Ns::Manifest, "file-entry") {
        let path = entry.attr(Ns::Manifest, "full-path").unwrap_or_default();
        if path.is_empty() || path.ends_with('/') {
            continue;
        }
        if !is_package_path(path) {
            return Err(fail(format!("unsafe package member name {path:?}")));
        }
        let media_type = entry.attr(Ns::Manifest, "media-type").unwrap_or_default();
        if entries
            .insert(path.to_owned(), media_type.to_owned())
            .is_some()
        {
            return Err(fail(format!("duplicate ODT manifest entry {path:?}")));
        }
    }
    Ok(entries)
}

fn is_package_path(path: &str) -> bool {
    !path.starts_with('/')
        && !path.contains('\\')
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// Extension and media type for the image formats recognized by signature.
fn sniff_image(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    let head = &bytes[..bytes.len().min(1024)];
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if head.starts_with(b"\xff\xd8\xff") {
        Some(("jpeg", "image/jpeg"))
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some(("gif", "image/gif"))
    } else if head.starts_with(b"%PDF") {
        Some(("pdf", "application/pdf"))
    } else if head.windows(4).any(|window| window == b"<svg") {
        Some(("svg", "image/svg+xml"))
    } else {
        None
    }
}

/// Give every image embedded in flat XML a package-style path.
fn register_flat_images(
    body: &mut Node,
    context: &mut ConversionContext,
    media: &mut HashMap<String, MediaAsset>,
) -> Result<(), FormatError> {
    fn visit(
        node: &mut Node,
        context: &mut ConversionContext,
        media: &mut HashMap<String, MediaAsset>,
        count: &mut usize,
    ) -> Result<(), FormatError> {
        if node.is(Ns::Draw, "image")
            && node.attr(Ns::Xlink, "href").is_none()
            && let Some(binary) = node.child(Ns::Office, "binary-data")
        {
            let encoded: String = binary.text().split_whitespace().collect();
            let bytes = STANDARD
                .decode(encoded)
                .map_err(|error| fail(format!("invalid embedded OpenDocument image: {error}")))?;
            let (extension, media_type) =
                sniff_image(&bytes).unwrap_or(("bin", "application/octet-stream"));
            *count += 1;
            let path = format!("Pictures/image{count}.{extension}");
            let asset = context
                .register_internal(path.clone(), Some(media_type.into()), bytes)
                .map_err(|error| fail(error.to_string()))?;
            node.set_attr(Ns::Xlink, "href", path.clone());
            media.insert(path, asset);
        }
        for child in node.elements_mut() {
            visit(child, context, media, count)?;
        }
        Ok(())
    }
    visit(body, context, media, &mut 0)
}

const CODE_STYLE: &str = "Source_20_Text";

struct TextReader<'a> {
    styles: &'a Styles,
    objects: &'a HashMap<String, String>,
    /// Text properties of the enclosing styles, innermost last.
    active: Vec<TextProps>,
    list_style: Option<&'a str>,
    list_level: usize,
    /// Next number for lists that continue an earlier list of the same style.
    list_counters: HashMap<&'a str, i64>,
    /// Identifier written for each bookmark or reference name.
    anchors: HashMap<String, String>,
    used_identifiers: HashSet<String>,
    budget: Budget,
    /// The `styles` extension: keep the names of styles.
    keeps_styles: bool,
}

impl<'a> TextReader<'a> {
    fn new(styles: &'a Styles, objects: &'a HashMap<String, String>) -> Self {
        Self {
            styles,
            objects,
            active: Vec::new(),
            list_style: None,
            list_level: 0,
            list_counters: HashMap::new(),
            anchors: HashMap::new(),
            used_identifiers: HashSet::new(),
            budget: Budget {
                remaining: EXPANSION_BUDGET,
                exhausted: false,
            },
            keeps_styles: false,
        }
    }

    fn unique_identifier(&mut self, base: &str) -> String {
        let mut candidate = base.to_owned();
        let mut suffix = 0usize;
        while !self.used_identifiers.insert(candidate.clone()) {
            suffix += 1;
            candidate = format!("{base}-{suffix}");
        }
        candidate
    }

    fn anchor(&mut self, name: &str) -> String {
        if let Some(anchor) = self.anchors.get(name) {
            return anchor.clone();
        }
        let anchor = self.unique_identifier("anchor");
        self.anchors.insert(name.to_owned(), anchor.clone());
        anchor
    }

    fn blocks(&mut self, node: &'a Node) -> Vec<Block> {
        let mut blocks = self.unfinished_blocks(node);
        finish_figures(&mut blocks);
        blocks
    }

    /// Blocks in which a lone captioned image is still an ordinary paragraph.
    fn unfinished_blocks(&mut self, node: &'a Node) -> Vec<Block> {
        let mut blocks = Vec::new();
        for child in node.elements() {
            let block = match (child.ns, child.name.as_str()) {
                (Ns::Text, "p") => self.paragraph(child),
                (Ns::Text, "h") => self.heading(child),
                (Ns::Text, "list") => self.list(child),
                (Ns::Text, "section") => Block::Div(Attr::empty(), self.blocks(child)),
                (Ns::Table, "table") => self.table(child),
                _ => continue,
            };
            push_block(&mut blocks, block);
        }
        blocks
    }

    fn paragraph(&mut self, node: &'a Node) -> Block {
        let style = node
            .attr(Ns::Text, "style-name")
            .filter(|name| self.styles.get(name).is_some());
        let container = node
            .attr(Ns::Text, "style-name")
            .filter(|_| self.keeps_styles && self.list_level == 0)
            .and_then(|name| self.styles.display_name(name))
            .filter(|name| {
                !matches!(
                    name.as_str(),
                    "Standard" | "Table Heading" | "Table Contents"
                )
            });
        let mut inlines = Vec::new();
        self.in_container(style, container.is_some(), &mut inlines, |reader, out| {
            reader.inlines(node, out);
        });
        let block = match style {
            Some(name) if self.styles.is_preformatted(name) => {
                Block::CodeBlock(Attr::empty(), stringify(&inlines))
            }
            Some(name) if self.list_level == 0 && self.styles.is_quote(name) => {
                Block::BlockQuote(vec![Block::Para(inlines)])
            }
            _ => Block::Para(inlines),
        };
        match container {
            Some(name) => Block::Div(custom_style(name), vec![block]),
            None => block,
        }
    }

    fn heading(&mut self, node: &'a Node) -> Block {
        let level = node
            .attr(Ns::Text, "outline-level")
            .and_then(|level| level.parse().ok())
            .unwrap_or(1);
        let mut inlines = Vec::new();
        self.inlines(node, &mut inlines);
        let base = match identifier(&stringify(&inlines)) {
            base if base.is_empty() => "section".to_owned(),
            base => base,
        };
        let identifier = self.unique_identifier(&base);
        self.anchors.insert(identifier.clone(), identifier.clone());
        Block::Header(
            level,
            Attr {
                identifier,
                ..Attr::empty()
            },
            inlines,
        )
    }

    fn list(&mut self, node: &'a Node) -> Block {
        let own_style = node.attr(Ns::Text, "style-name");
        let outer_style = self.list_style;
        self.list_style = own_style.or(outer_style);
        self.list_level += 1;
        let marker = self.styles.list_level(self.list_style, self.list_level);
        let items: Vec<_> = node
            .elements()
            .filter(|child| child.is(Ns::Text, "list-item") || child.is(Ns::Text, "list-header"))
            .map(|item| {
                let mut blocks = self.unfinished_blocks(item);
                tighten(&mut blocks);
                finish_figures(&mut blocks);
                blocks
            })
            .collect();
        self.list_level -= 1;
        self.list_style = outer_style;
        let ListLevel::Number(mut attributes) = marker else {
            return Block::BulletList(items);
        };
        if self.list_level == 0
            && let Some(style) = own_style
        {
            if node.attr(Ns::Text, "continue-numbering") == Some("true")
                && let Some(next) = self.list_counters.get(style)
            {
                attributes.start = *next;
            }
            let count = i64::try_from(items.len()).unwrap_or(i64::MAX);
            self.list_counters
                .insert(style, attributes.start.saturating_add(count));
        }
        Block::OrderedList(attributes, items)
    }

    fn table(&mut self, node: &'a Node) -> Block {
        let mut head = Vec::new();
        let mut body = Vec::new();
        self.table_rows(node, false, &mut head, &mut body);
        let columns = head
            .iter()
            .chain(&body)
            .map(|row: &Vec<Cell>| {
                row.iter()
                    .map(|cell| usize::try_from(cell.column_span).unwrap_or(0))
                    .fold(0usize, usize::saturating_add)
            })
            .max()
            .unwrap_or(0);
        let columns = self.budget.afford(columns, COLUMN_COST);
        Block::Table(Box::new(Table {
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
                columns
            ],
            head: TableHead {
                attr: Attr::empty(),
                rows: lay_out_rows(head, columns, &mut self.budget),
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: lay_out_rows(body, columns, &mut self.budget),
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        }))
    }

    fn table_rows(
        &mut self,
        node: &'a Node,
        in_head: bool,
        head: &mut Vec<Vec<Cell>>,
        body: &mut Vec<Vec<Cell>>,
    ) {
        for child in node.elements().filter(|child| child.ns == Ns::Table) {
            match child.name.as_str() {
                "table-header-rows" => self.table_rows(child, true, head, body),
                "table-rows" | "table-row-group" => self.table_rows(child, in_head, head, body),
                "table-row" => {
                    let before = self.budget.remaining;
                    let row = self.table_cells(child);
                    let copies = self.extra_copies(child, "number-rows-repeated", before);
                    let rows = if in_head { &mut *head } else { &mut *body };
                    rows.extend(std::iter::repeat_n(row, copies + 1));
                }
                _ => {}
            }
        }
    }

    /// How many more times to repeat an element that has just been read. A copy
    /// costs its source plus whatever was expanded inside it.
    fn extra_copies(&mut self, node: &Node, attribute: &str, budget_before: usize) -> usize {
        let wanted = count_attribute(node, attribute).saturating_sub(1);
        if wanted == 0 {
            return 0;
        }
        let expanded = budget_before - self.budget.remaining;
        self.budget
            .afford(wanted, source_cost(node).saturating_add(expanded))
    }

    fn table_cells(&mut self, row: &'a Node) -> Vec<Cell> {
        let mut cells = Vec::new();
        for node in row.children_named(Ns::Table, "table-cell") {
            let before = self.budget.remaining;
            let mut blocks = self.unfinished_blocks(node);
            tighten(&mut blocks);
            finish_figures(&mut blocks);
            let span = |name| {
                node.attr(Ns::Table, name)
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(1)
            };
            let cell = Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: span("number-rows-spanned"),
                column_span: span("number-columns-spanned"),
                blocks,
            };
            let copies = self.extra_copies(node, "number-columns-repeated", before);
            cells.extend(std::iter::repeat_n(cell, copies + 1));
        }
        cells
    }

    /// Read inline content under a style whose name a container may tell. The
    /// formatting of a named style is then left to the container, and only
    /// matters for what formatting inside it changes.
    fn in_container(
        &mut self,
        style: Option<&'a str>,
        is_named: bool,
        out: &mut Vec<Inline>,
        content: impl FnOnce(&mut Self, &mut Vec<Inline>),
    ) {
        let silent = style
            .filter(|name| is_named && !self.styles.is_automatic(name) && *name != CODE_STYLE)
            .and_then(|name| self.styles.get(name));
        let Some(style) = silent else {
            self.styled(style, out, content);
            return;
        };
        self.active.extend(style.text);
        content(self, out);
        if style.text.is_some() {
            self.active.pop();
        }
    }

    /// Read inline content under a style, wrapping it in the markup for every
    /// property in which the style differs from the one enclosing it.
    fn styled(
        &mut self,
        style_name: Option<&'a str>,
        out: &mut Vec<Inline>,
        content: impl FnOnce(&mut Self, &mut Vec<Inline>),
    ) {
        let Some(style) = style_name.and_then(|name| self.styles.get(name)) else {
            content(self, out);
            return;
        };
        if style_name == Some(CODE_STYLE) {
            let mut code = Vec::new();
            content(self, &mut code);
            push_inline(out, Inline::Code(Attr::empty(), stringify(&code)));
            return;
        }
        let Some(props) = style.text else {
            content(self, out);
            return;
        };
        let previous = match self.active.last() {
            Some(previous) => Baseline::Known(*previous),
            None => self.styles.baseline(style),
        };
        self.active.push(props);
        let mut inlines = Vec::new();
        content(self, &mut inlines);
        self.active.pop();
        let (strike, bold, italic, moved) = match previous {
            Baseline::Known(previous) => (
                previous.strike != props.strike,
                previous.bold != props.bold,
                previous.italic != props.italic || previous.underline != props.underline,
                previous.position != props.position,
            ),
            Baseline::Unspecified => (true, true, true, true),
        };
        if strike {
            inlines = vec![Inline::Strikeout(inlines)];
        }
        if bold {
            inlines = vec![Inline::Strong(inlines)];
        }
        if italic {
            inlines = vec![Inline::Emph(inlines)];
        }
        match props.position {
            VerticalPosition::Super if moved => inlines = vec![Inline::Superscript(inlines)],
            VerticalPosition::Sub if moved => inlines = vec![Inline::Subscript(inlines)],
            _ => {}
        }
        extend_inlines(out, inlines);
    }

    fn inlines(&mut self, node: &'a Node, out: &mut Vec<Inline>) {
        for part in &node.content {
            match part {
                Content::Text(text) => push_text(out, text),
                Content::Element(child) => self.inline(child, out),
            }
        }
    }

    fn inline(&mut self, node: &'a Node, out: &mut Vec<Inline>) {
        if node.is(Ns::Draw, "frame") {
            self.frame(node, out);
            return;
        }
        if node.ns != Ns::Text {
            return;
        }
        let name_attribute = node.attr(Ns::Text, "name");
        match node.name.as_str() {
            "span" => {
                let style = node.attr(Ns::Text, "style-name");
                let container = style
                    .filter(|_| self.keeps_styles)
                    .and_then(|name| self.styles.display_name(name))
                    .filter(|name| {
                        !matches!(
                            name.as_str(),
                            "Emphasis" | "Strong Emphasis" | "Source Text" | "Internet link"
                        )
                    });
                let Some(container) = container else {
                    self.styled(style, out, |reader, out| reader.inlines(node, out));
                    return;
                };
                let mut content = Vec::new();
                self.in_container(style, true, &mut content, |reader, out| {
                    reader.inlines(node, out);
                });
                out.push(Inline::Span(custom_style(container), content));
            }
            "s" => {
                let count = node
                    .attr(Ns::Text, "c")
                    .map_or(1, |count| count.parse().unwrap_or(1));
                let count = self.budget.afford(count, INLINE_COST);
                extend_inlines(out, vec![Inline::Space; count]);
            }
            "tab" => push_inline(out, Inline::Space),
            "line-break" => push_inline(out, Inline::LineBreak),
            "a" => {
                let mut content = Vec::new();
                self.inlines(node, &mut content);
                let target = Target {
                    url: outside_package(node.attr(Ns::Xlink, "href").unwrap_or_default())
                        .to_owned(),
                    title: node
                        .attr(Ns::Office, "title")
                        .unwrap_or_default()
                        .to_owned(),
                };
                push_inline(out, Inline::Link(Attr::empty(), content, target));
            }
            "note" => {
                let blocks = node
                    .child(Ns::Text, "note-body")
                    .map(|body| self.blocks(body))
                    .unwrap_or_default();
                push_inline(out, Inline::Note(blocks));
            }
            "bookmark" | "bookmark-start" => {
                if let Some(name) = name_attribute {
                    let anchor = self.anchor(name);
                    push_inline(out, empty_span(anchor));
                }
            }
            "reference-mark-start" => {
                if let Some(name) = name_attribute {
                    self.anchors.insert(name.to_owned(), name.to_owned());
                    self.used_identifiers.insert(name.to_owned());
                    push_inline(out, empty_span(name.to_owned()));
                }
            }
            "bookmark-ref" | "reference-ref" => {
                let mut content = Vec::new();
                self.inlines(node, &mut content);
                if let Some(name) = node.attr(Ns::Text, "ref-name") {
                    let target = Target {
                        url: format!("#{}", self.anchor(name)),
                        title: String::new(),
                    };
                    content = vec![Inline::Link(Attr::empty(), content, target)];
                }
                extend_inlines(out, content);
            }
            "bibliography-mark" => {
                let mut content = Vec::new();
                self.inlines(node, &mut content);
                let citation = Citation {
                    id: node
                        .attr(Ns::Text, "identifier")
                        .unwrap_or_default()
                        .to_owned(),
                    prefix: Vec::new(),
                    suffix: Vec::new(),
                    mode: CitationMode::NormalCitation,
                    note_number: 0,
                    hash: 0,
                };
                push_inline(out, Inline::Cite(vec![citation], content));
            }
            "ruby" => {
                if let Some(base) = node.child(Ns::Text, "ruby-base") {
                    self.inlines(base, out);
                }
            }
            name if TRANSPARENT_FIELDS.contains(&name) => self.inlines(node, out),
            _ => {}
        }
    }

    fn frame(&mut self, node: &'a Node, out: &mut Vec<Inline>) {
        for child in node.elements().filter(|child| child.ns == Ns::Draw) {
            match child.name.as_str() {
                "object" => {
                    let tex = match child.attr(Ns::Xlink, "href") {
                        Some(href) => self.objects.get(href).cloned(),
                        None => child.child(Ns::Math, "math").and_then(formula_tex),
                    };
                    if let Some(tex) = tex {
                        push_inline(out, Inline::Math(MathType::DisplayMath, tex));
                        return;
                    }
                }
                "image" => {
                    if let Some(url) = child.attr(Ns::Xlink, "href")
                        && !url.is_empty()
                    {
                        push_inline(out, frame_image(node, outside_package(url)));
                    }
                    return;
                }
                "text-box" => {
                    if let Some(image) = self.captioned_image(child) {
                        push_inline(out, image);
                    }
                    return;
                }
                _ => {}
            }
        }
    }

    /// The first paragraph of a text box, when it holds an image and caption.
    fn captioned_image(&mut self, text_box: &'a Node) -> Option<Inline> {
        let paragraph = text_box.child(Ns::Text, "p")?;
        let Block::Para(mut inlines) = self.paragraph(paragraph) else {
            return None;
        };
        let position = inlines
            .iter()
            .position(|inline| matches!(inline, Inline::Image(..)))?;
        let caption = inlines.split_off(position + 1);
        match inlines.pop() {
            Some(Inline::Image(attr, _, mut target)) => {
                target.title.insert_str(0, "fig:");
                Some(Inline::Image(attr, caption, target))
            }
            _ => None,
        }
    }
}

fn count_attribute(node: &Node, name: &str) -> usize {
    node.attr(Ns::Table, name)
        .and_then(|value| value.parse().ok())
        .unwrap_or(1)
}

fn empty_span(identifier: String) -> Inline {
    Inline::Span(
        Attr {
            identifier,
            ..Attr::empty()
        },
        Vec::new(),
    )
}

/// An address as seen from beside the document. Inside, addresses are relative
/// to the package itself, so those that leave it go up once.
fn outside_package(url: &str) -> &str {
    url.strip_prefix("../").unwrap_or(url)
}

fn frame_image(frame: &Node, url: &str) -> Inline {
    let mut attr = Attr::empty();
    for name in ["width", "height"] {
        if let Some(value) = frame.attr(Ns::Svg, name) {
            attr.key_values.push((name.to_owned(), value.to_owned()));
        }
    }
    let title = frame
        .child(Ns::Svg, "title")
        .map(|title| identifier(&title.text()))
        .unwrap_or_default();
    Inline::Image(
        attr,
        Vec::new(),
        Target {
            url: url.to_owned(),
            title,
        },
    )
}

/// Place cells on a grid of `columns`, dropping cells that do not fit, cutting
/// spans at the table edges and filling the gaps with empty cells.
fn lay_out_rows(rows: Vec<Vec<Cell>>, columns: usize, budget: &mut Budget) -> Vec<Row> {
    let row_count = rows.len();
    let mut covered = vec![0usize; columns];
    rows.into_iter()
        .enumerate()
        .map(|(row_index, source)| {
            let rows_left = row_count - row_index;
            let mut source = source.into_iter();
            let mut cells = Vec::new();
            let mut column = 0;
            while column < columns {
                if covered[column] > 0 {
                    if budget.afford(1, 1) == 0 {
                        break;
                    }
                    covered[column] -= 1;
                    column += 1;
                    continue;
                }
                let mut cell = match source.next() {
                    Some(cell) => cell,
                    None if budget.afford(1, CELL_COST) == 0 => break,
                    None => Cell {
                        attr: Attr::empty(),
                        alignment: Alignment::Default,
                        row_span: 1,
                        column_span: 1,
                        blocks: Vec::new(),
                    },
                };
                let span = usize::try_from(cell.column_span).unwrap_or(1).max(1);
                let width = covered[column..]
                    .iter()
                    .take(span)
                    .take_while(|rows| **rows == 0)
                    .count();
                let height = usize::try_from(cell.row_span)
                    .unwrap_or(1)
                    .clamp(1, rows_left);
                covered[column..column + width].fill(height - 1);
                cell.column_span = width as i64;
                cell.row_span = height as i64;
                cells.push(cell);
                column += width;
            }
            Row {
                attr: Attr::empty(),
                cells,
            }
        })
        .collect()
}

fn custom_style(name: String) -> Attr {
    Attr {
        key_values: vec![("custom-style".into(), name)],
        ..Attr::empty()
    }
}

/// Append a block, joining runs of quotations and of preformatted lines.
fn push_block(blocks: &mut Vec<Block>, block: Block) {
    match (blocks.last_mut(), block) {
        (Some(Block::BlockQuote(quote)), Block::BlockQuote(more)) => quote.extend(more),
        (Some(Block::CodeBlock(_, code)), Block::CodeBlock(_, more)) => {
            code.push('\n');
            code.push_str(&more);
        }
        (Some(Block::Div(attr, code)), Block::Div(other, more))
            if *attr == other
                && matches!(code.as_slice(), [Block::CodeBlock(..)])
                && matches!(more.as_slice(), [Block::CodeBlock(..)]) =>
        {
            more.into_iter().for_each(|line| push_block(code, line));
        }
        (_, block) => blocks.push(block),
    }
}

/// Make a trailing paragraph tight when it is the only one in its container.
fn tighten(blocks: &mut [Block]) {
    let paragraphs = blocks
        .iter()
        .filter(|block| matches!(block, Block::Para(_)))
        .count();
    if let [.., last @ Block::Para(_)] = blocks
        && paragraphs == 1
        && let Block::Para(inlines) = last
    {
        *last = Block::Plain(std::mem::take(inlines));
    }
}

fn finish_figures(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::BlockQuote(children) => finish_figures(children),
            Block::Para(inlines) => {
                if let [Inline::Image(attr, caption, target)] = inlines.as_slice()
                    && target.title.starts_with("fig:")
                {
                    let image = Inline::Image(
                        attr.clone(),
                        caption.clone(),
                        Target {
                            url: target.url.clone(),
                            title: String::new(),
                        },
                    );
                    *block = Block::Figure(
                        Attr::empty(),
                        Caption {
                            short: None,
                            long: vec![Block::Plain(caption.clone())],
                        },
                        vec![Block::Plain(vec![image])],
                    );
                }
            }
            _ => {}
        }
    }
}

fn push_text(out: &mut Vec<Inline>, text: &str) {
    let is_space = |character: char| matches!(character, ' ' | '\t' | '\n' | '\r');
    let mut rest = text;
    while !rest.is_empty() {
        let word_end = rest.find(is_space).unwrap_or(rest.len());
        let (word, after) = rest.split_at(word_end);
        if !word.is_empty() {
            push_inline(out, Inline::Str(word.to_owned()));
        }
        let space_end = after
            .find(|character| !is_space(character))
            .unwrap_or(after.len());
        let (space, next) = after.split_at(space_end);
        if space.contains('\n') {
            push_inline(out, Inline::SoftBreak);
        } else if !space.is_empty() {
            push_inline(out, Inline::Space);
        }
        rest = next;
    }
}

/// Append inlines, merging only where the two sequences meet.
fn extend_inlines(out: &mut Vec<Inline>, inlines: Vec<Inline>) {
    let mut inlines = inlines.into_iter();
    if let Some(first) = inlines.next() {
        push_inline(out, first);
    }
    out.extend(inlines);
}

fn push_inline(out: &mut Vec<Inline>, inline: Inline) {
    use Inline::{
        Emph, LineBreak, SoftBreak, Space, Str, Strikeout, Strong, Subscript, Superscript,
    };
    match (out.last_mut(), inline) {
        (Some(Str(text)), Str(more)) => text.push_str(&more),
        (Some(Emph(children)), Emph(more))
        | (Some(Strong(children)), Strong(more))
        | (Some(Strikeout(children)), Strikeout(more))
        | (Some(Superscript(children)), Superscript(more))
        | (Some(Subscript(children)), Subscript(more)) => children.extend(more),
        (Some(Space | SoftBreak | LineBreak), Space) | (Some(SoftBreak | LineBreak), SoftBreak) => {
        }
        (Some(last @ (Space | SoftBreak)), inline @ (SoftBreak | LineBreak)) => *last = inline,
        (_, inline) => out.push(inline),
    }
}

/// Text of an inline sequence; notes contribute nothing and breaks are spaces.
fn stringify(inlines: &[Inline]) -> String {
    fn visit(inlines: &[Inline], text: &mut String) {
        for inline in inlines {
            match inline {
                Inline::Str(value) | Inline::Code(_, value) | Inline::Math(_, value) => {
                    text.push_str(value);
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
                | Inline::Cite(_, children)
                | Inline::Link(_, children, _)
                | Inline::Image(_, children, _)
                | Inline::Span(_, children) => visit(children, text),
                Inline::RawInline(..) | Inline::Note(_) => {}
            }
        }
    }
    let mut text = String::new();
    visit(inlines, &mut text);
    text
}

/// Pandoc-style identifier: lower case, words joined by hyphens, and nothing
/// before the first letter.
fn identifier(text: &str) -> String {
    let kept: String = text
        .chars()
        .filter(|character| {
            character.is_alphanumeric()
                || character.is_whitespace()
                || matches!(character, '_' | '-' | '.')
        })
        // One character maps to one character, so `İ` becomes a plain `i`.
        .filter_map(|character| character.to_lowercase().next())
        .collect();
    let joined = kept.split_whitespace().collect::<Vec<_>>().join("-");
    joined
        .trim_start_matches(|character: char| !character.is_alphabetic())
        .to_owned()
}

/// Record the media behind every image, in reading order.
fn attach_media(
    document: &mut Document,
    context: &mut ConversionContext,
    package_media: &HashMap<String, MediaAsset>,
    is_package: bool,
) {
    let mut urls = Vec::new();
    let collected: Result<(), std::convert::Infallible> =
        walk_document_inlines(document, &mut |event| {
            if let InlineEvent::Start(InlineStart::Image(_, target)) = event {
                urls.push(target.url.clone());
            }
            Ok(())
        });
    let Ok(()) = collected;
    for url in urls {
        let is_data = url
            .get(..5)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"));
        let asset = match package_media.get(&url) {
            Some(asset) => asset.clone(),
            None if is_package && !is_data => continue,
            None => match context.resolve(&url) {
                Ok(ResolvedResource::Embedded { asset, .. }) => asset,
                Ok(ResolvedResource::Remote(_)) | Err(_) => continue,
            },
        };
        let Some(logical_path) = asset.logical_paths.first().cloned() else {
            continue;
        };
        let digest = asset.digest;
        if document.media.insert(asset).is_ok() {
            document.media_references.push(MediaReference {
                logical_path,
                digest,
            });
        }
    }
}
