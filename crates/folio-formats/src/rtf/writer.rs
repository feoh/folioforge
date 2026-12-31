//! RTF writer.
//!
//! List markers and table cells are applied to text that is already rendered:
//! an item's first block takes the marker in place of its indentation, whatever
//! kind of block that is.
use super::FORMAT;
use crate::image_size::{self, ImageSize, Length, pdf::Budget};
use crate::layout::blocks::list_markers;
use crate::layout::{Doc, text};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::roff::writer::expand_spans;
use crate::template;
use crate::wiki::blocks_to_inlines;
use base64::Engine as _;
use folio_core::media_types;
use folio_core::model::{
    Alignment, Attr, Block, DiagnosticCode, Document, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, MathType, MediaAsset, MetaValue, QuoteType, Row, Table, Target,
};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::{collections::HashMap, fmt::Write as _};

const TWIPS_PER_POINT: f64 = 20.0;
const POINTS_PER_INCH: f64 = 72.0;
const LIST_INDENT: usize = 360;
const QUOTE_INDENT: usize = 720;
const TABLE_WIDTH: usize = 8640;

pub struct RtfWriter;

impl Writer for RtfWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut renderer = Renderer {
            font_size: FONT_SIZE,
            document,
            context,
            natural_sizes: HashMap::new(),
            pdf_budget: Budget::default(),
            lists: Vec::new(),
            list_depth: 0,
            unnumbered: false,
        };
        renderer.unnumbered = true;
        let mut variables = template::begin(document, options, &mut renderer)?;
        renderer.unnumbered = false;
        if let Some(variables) = &mut variables {
            let earlier = renderer.context.take_warnings();
            for name in ["title", "author", "date"] {
                let text = match document.metadata.get(name) {
                    // A single paragraph stands for its text, but not a `Plain`.
                    Some(MetaValue::Blocks(blocks)) => match blocks.as_slice() {
                        [Block::Para(text)] => text.clone(),
                        _ => continue,
                    },
                    Some(MetaValue::String(_)) => continue,
                    _ if name == "author" => continue,
                    _ => template::line_field(document, name),
                };
                let is_user_set = options.template.variables.value(name).is_some();
                if !text.is_empty() && !is_user_set {
                    let text = template::FragmentWriter::inlines(&mut renderer, &text)?;
                    variables.insert(name, text);
                }
            }
            crate::math::drop_repeated_warnings(renderer.context, earlier);
            if let Some(size) = variables.text("fontsize") {
                renderer.font_size = half_points(&size.render(None)).unwrap_or(FONT_SIZE);
            }
        }
        let place = renderer.place();
        let mut body = renderer.blocks(&document.blocks, place);
        if !body.ends_with('\n') {
            body.push('\n');
        }
        if let Some(variables) = &mut variables {
            let list_tables = list_tables(&renderer.lists);
            variables.define("listtable", list_tables);
            renderer.unnumbered = true;
            if !template::line_field(document, "title").is_empty()
                || !template::line_field(document, "date").is_empty()
                || !template::authors(document).is_empty()
            {
                variables.define("spacer", true);
            }
            if options.table_of_contents {
                let contents = renderer.table_of_contents(document, options);
                variables.define("toc", contents.clone());
                variables.define("table-of-contents", contents);
            }
        }
        let output = match variables {
            Some(variables) => template::fill(FORMAT, options, variables, text(&body))?,
            None => body,
        };
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new(FORMAT, format!("failed writing output: {error}")))
    }
}

/// Where a block goes: its left indentation in twips and its alignment.
#[derive(Clone, Copy)]
struct Place {
    /// In half points.
    font_size: u32,
    indent: usize,
    alignment: &'static str,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            font_size: FONT_SIZE,
            indent: 0,
            alignment: "\\ql ",
        }
    }
}

impl Place {
    fn indented(self, amount: usize) -> Self {
        Self {
            indent: self.indent + amount,
            ..self
        }
    }
}

/// A list that has an entry in the list table.
struct NumberedList {
    depth: usize,
    /// `None` for bullets.
    attributes: Option<ListAttributes>,
}

impl template::FragmentWriter for Renderer<'_> {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let source = Renderer::inlines(self, inlines);
        Ok(text(&source.replace("\\fs24", "\\fs12")))
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let outer = std::mem::replace(&mut self.font_size, FONT_SIZE / 2);
        let source = Renderer::blocks(self, blocks, self.place());
        self.font_size = outer;
        Ok(text(&source.replace("\\fs24", "\\fs12")))
    }
}

/// Half points of ordinary text.
const FONT_SIZE: u32 = 24;

struct Renderer<'a> {
    font_size: u32,
    document: &'a Document,
    context: &'a mut ConversionContext,
    /// The sizes of the images that were measured, by address.
    natural_sizes: HashMap<String, Option<ImageSize>>,
    pdf_budget: Budget,
    lists: Vec<NumberedList>,
    list_depth: usize,
    /// Notes, tables and definitions hold lists that only look like lists.
    unnumbered: bool,
}

impl Renderer<'_> {
    fn place(&self) -> Place {
        Place {
            font_size: self.font_size,
            ..Place::default()
        }
    }

    fn blocks(&mut self, blocks: &[Block], place: Place) -> String {
        blocks
            .iter()
            .map(|block| self.block(block, place))
            .collect()
    }

    fn block(&mut self, block: &Block, place: Place) -> String {
        match block {
            Block::Plain(inlines) => paragraph(0, place, &self.inlines(inlines)),
            Block::Para(inlines) => paragraph(180, place, &self.inlines(inlines)),
            Block::Header(level, _, inlines) => {
                let content = format!(
                    "\\outlinelevel{} \\b \\fs{} {}",
                    level.saturating_sub(1),
                    i64::from(self.font_size + 12).saturating_sub(level.saturating_mul(2)),
                    self.inlines(inlines)
                );
                paragraph(180, place, &content)
            }
            Block::LineBlock(lines) => {
                let lines: Vec<_> = lines.iter().map(|line| self.inlines(line)).collect();
                paragraph(180, place, &lines.join("\\line "))
            }
            Block::CodeBlock(_, code) => paragraph(
                180,
                Place {
                    alignment: "\\ql ",
                    ..place
                },
                &format!("\\f1 \\fs{} {}", self.font_size, escape_code(code)),
            ),
            Block::RawBlock(format, text) if format.eq_ignore_ascii_case(FORMAT) => text.clone(),
            Block::RawBlock(_, _) => String::new(),
            Block::HorizontalRule => {
                let centered = Place {
                    alignment: "\\qc ",
                    ..place
                };
                paragraph(180, centered, "\\emdash\\emdash\\emdash\\emdash\\emdash")
            }
            Block::BlockQuote(children) => self.blocks(children, place.indented(QUOTE_INDENT)),
            Block::Div(_, children) => self.blocks(children, place),
            Block::BulletList(items) => {
                let marker = if place.indent.is_multiple_of(QUOTE_INDENT) {
                    "\\bullet "
                } else {
                    "\\endash "
                };
                self.list(items, None, vec![marker.to_owned(); items.len()], place)
            }
            Block::OrderedList(attributes, items) => {
                let mut shown = *attributes;
                if shown.style == ListNumberStyle::DefaultStyle
                    && shown.delimiter == ListNumberDelimiter::DefaultDelim
                    && !place.indent.is_multiple_of(QUOTE_INDENT)
                {
                    shown.style = ListNumberStyle::LowerAlpha;
                }
                let markers = list_markers(shown, items.len());
                self.list(items, Some(*attributes), markers, place)
            }
            Block::DefinitionList(items) => {
                let numbered = std::mem::replace(&mut self.unnumbered, true);
                let mut output = String::new();
                for (term, definitions) in items {
                    output.push_str(&paragraph(0, place, &self.inlines(term)));
                    for definition in definitions {
                        output.push_str(&self.blocks(definition, place.indented(LIST_INDENT)));
                    }
                }
                self.unnumbered = numbered;
                space_at_end(output)
            }
            Block::Table(table) => self.table(table, place),
            Block::Figure(_, caption, children) => {
                let mut output = self.blocks(children, place);
                let numbered = std::mem::replace(&mut self.unnumbered, true);
                output.push_str(&self.blocks(&caption.long, place));
                self.unnumbered = numbered;
                output
            }
        }
    }

    fn list(
        &mut self,
        items: &[Vec<Block>],
        attributes: Option<ListAttributes>,
        markers: Vec<String>,
        place: Place,
    ) -> String {
        let depth = self.list_depth;
        let number = (!self.unnumbered).then(|| {
            self.lists.push(NumberedList { depth, attributes });
            self.lists.len()
        });
        self.list_depth += 1;
        let inner = place.indented(LIST_INDENT);
        let mut output = String::new();
        for (item, marker) in items.iter().zip(markers) {
            let (label, continuation) = match number {
                Some(number) => {
                    let level = format!("\\ls{number}\\ilvl{depth}");
                    (
                        format!("{level}\\tx{LIST_INDENT} {{\\listtext\\tab {marker}\\tab}}"),
                        Some(level),
                    )
                }
                None => (format!(" {marker}\\tx{LIST_INDENT}\\tab"), None),
            };
            let Some((first, rest)) = item.split_first() else {
                let separator = if number.is_some() { "" } else { " " };
                let content = format!("{}{separator}", label.trim_start());
                output.push_str(&hanging_paragraph(inner, &content));
                continue;
            };
            output.push_str(&insert_label(&self.block(first, inner), &label));
            for block in rest {
                let text = self.block(block, inner);
                match &continuation {
                    Some(level)
                        if !matches!(block, Block::BulletList(_) | Block::OrderedList(_, _)) =>
                    {
                        output.push_str(&text.replacen("\\fi", &format!("{level}\\fi"), 1));
                    }
                    _ => output.push_str(&text),
                }
            }
        }
        self.list_depth = depth;
        space_at_end(output)
    }

    fn table(&mut self, table: &Table, place: Place) -> String {
        let columns = table.columns.len();
        let numbered = std::mem::replace(&mut self.unnumbered, true);
        let mut output = String::new();
        let widths = cell_edges(table);
        let head = expand_spans(&table.head.rows, columns);
        let has_head = head
            .first()
            .is_some_and(|cells| cells.iter().any(|cell| !cell.is_empty()));
        for (index, cells) in head.iter().enumerate() {
            if index > 0 || has_head {
                output.push_str(&self.row(table, cells, &widths, index == 0, place));
            }
        }
        let foot = std::iter::once(&table.foot.rows);
        let sections = table
            .bodies
            .iter()
            .flat_map(|body| [&body.intermediate_head, &body.body_rows])
            .chain(foot);
        for rows in sections {
            for cells in expand_spans(rows as &[Row], columns) {
                output.push_str(&self.row(table, &cells, &widths, false, place));
            }
        }
        self.unnumbered = numbered;
        let caption = self.inlines(&blocks_to_inlines(&table.caption.long));
        output.push_str(&paragraph(180, place, &caption));
        output
    }

    fn row(
        &mut self,
        table: &Table,
        cells: &[&[Block]],
        edges: &[usize],
        header: bool,
        place: Place,
    ) -> String {
        let border = if header { "\\clbrdrb\\brdrs" } else { "" };
        let mut output = "{\n\\trowd \\trgaph120\n".to_owned();
        for edge in edges {
            let _ = write!(output, "{border}\\cellx{edge}");
        }
        output.push_str("\n\\trkeep\\intbl\n{\n");
        for (column, cell) in table.columns.iter().zip(cells) {
            let place = Place {
                alignment: match column.alignment {
                    Alignment::Right => "\\qr ",
                    Alignment::Center => "\\qc ",
                    Alignment::Default | Alignment::Left => "\\ql ",
                },
                ..place
            };
            let content = self.blocks(cell, place);
            let _ = writeln!(
                output,
                "{{{}\\cell}}",
                content.replace("\\pard", "\\pard\\intbl")
            );
        }
        output.push_str("}\n\\intbl\\row}\n");
        output
    }

    fn inlines(&mut self, inlines: &[Inline]) -> String {
        let mut output = String::new();
        for inline in inlines {
            self.inline(inline, &mut output);
        }
        output
    }

    fn inline(&mut self, inline: &Inline, output: &mut String) {
        match inline {
            Inline::Str(text) => output.push_str(&escape(text)),
            Inline::Space | Inline::SoftBreak => output.push(' '),
            Inline::LineBreak => output.push_str("\\line "),
            Inline::Emph(children) => self.group("\\i", children, output),
            Inline::Underline(children) => self.group("\\ul", children, output),
            Inline::Strong(children) => self.group("\\b", children, output),
            Inline::Strikeout(children) => self.group("\\strike", children, output),
            Inline::Superscript(children) => self.group("\\super", children, output),
            Inline::Subscript(children) => self.group("\\sub", children, output),
            Inline::SmallCaps(children) => self.group("\\scaps", children, output),
            Inline::Quoted(kind, children) => {
                let (open, close) = match kind {
                    QuoteType::SingleQuote => ("\u{2018}", "\u{2019}"),
                    QuoteType::DoubleQuote => ("\u{201c}", "\u{201d}"),
                };
                output.push_str(&escape(open));
                output.push_str(&self.inlines(children));
                output.push_str(&escape(close));
            }
            Inline::Cite(_, children) | Inline::Span(_, children) => {
                output.push_str(&self.inlines(children));
            }
            Inline::Code(_, text) => {
                let _ = write!(
                    output,
                    "{{\\f1 \\fs{} {}}}",
                    self.font_size,
                    escape_code(text)
                );
            }
            Inline::Math(kind, source) => self.math(kind, source, output),
            Inline::RawInline(format, text) if format.eq_ignore_ascii_case(FORMAT) => {
                output.push_str(text)
            }
            Inline::RawInline(_, _) => {}
            Inline::Link(_, label, target) => {
                let _ = write!(
                    output,
                    "{{\\field{{\\*\\fldinst{{HYPERLINK \"{}\"}}}}{{\\fldrslt{{\\ul\n{}\n}}}}}}\n",
                    escape_link_target(&target.url),
                    self.inlines(label)
                );
            }
            Inline::Image(attributes, _, target) => self.image(attributes, target, output),
            Inline::Note(blocks) => {
                let numbered = std::mem::replace(&mut self.unnumbered, true);
                let content = self.blocks(blocks, self.place());
                self.unnumbered = numbered;
                let _ = write!(
                    output,
                    "{{\\super\\chftn}}{{\\*\\footnote\\chftn\\~\\plain\\pard {content}}}"
                );
            }
        }
    }

    fn group(&mut self, control: &str, children: &[Inline], output: &mut String) {
        let _ = write!(output, "{{{control} {}}}", self.inlines(children));
    }

    fn math(&mut self, kind: &MathType, source: &str, output: &mut String) {
        match crate::texmath::tex_to_inlines(source) {
            Ok(inlines) => output.push_str(&self.inlines(&inlines)),
            Err(error) => {
                crate::math::warn_unconverted(self.context, source, error);
                let delimiter = match kind {
                    MathType::InlineMath => "$",
                    MathType::DisplayMath => "$$",
                };
                output.push_str(&escape(&format!("{delimiter}{source}{delimiter}")));
            }
        }
    }

    fn image(&mut self, attributes: &Attr, target: &Target, output: &mut String) {
        let picture = self
            .image_bytes(&target.url)
            .and_then(|(bytes, media_type)| {
                // As in Pandoc, the name decides, whatever the file holds.
                let kind = match media_type.as_deref() {
                    Some("image/png") => "\\pngblip",
                    Some("image/jpeg") => "\\jpegblip",
                    _ => return Err("image is not a jpeg or png".to_owned()),
                };
                if bytes.is_empty() {
                    return Err("image contained no data".to_owned());
                }
                let size = match self.natural_sizes.get(&target.url) {
                    Some(size) => *size,
                    None => {
                        let size = ImageSize::read(&bytes)
                            .or_else(|| mislabelled_size(&bytes, &mut self.pdf_budget));
                        self.pdf_budget
                            .warn_if_doubtful(size.is_some(), &target.url, self.context);
                        self.natural_sizes.insert(target.url.clone(), size);
                        size
                    }
                };
                Ok((bytes, kind, size))
            });
        let (bytes, kind, size) = match picture {
            Ok(picture) => picture,
            Err(reason) => {
                self.context.warn(
                    DiagnosticCode::ResourceNotFound,
                    format!("could not fetch resource {}: {reason}", target.url),
                    None,
                );
                let _ = write!(
                    output,
                    "{{\\cf1 [image: {}]\\cf0}}",
                    escape_fallback_text(&target.url)
                );
                return;
            }
        };
        let _ = write!(output, "{{\\pict{kind}");
        if let Some(size) = size {
            let pixel_aspect_ratio = crate::docx::writer::pictures::pixel_aspect_ratio(&bytes)
                .unwrap_or(size.width / size.height);
            let (width, height) = display_size(attributes, size, pixel_aspect_ratio);
            let _ = write!(
                output,
                "\\picw{}\\pich{}\\picwgoal{}\\pichgoal{}",
                size.width as i64,
                size.height as i64,
                (width * TWIPS_PER_POINT).floor() as i64,
                (height * TWIPS_PER_POINT).floor() as i64
            );
        } else {
            self.context.warn(
                DiagnosticCode::ResourceNotFound,
                format!(
                    "Could not determine image size for {}: {}",
                    target.url,
                    image_size::unknown_size_reason(&bytes)
                ),
                None,
            );
        }
        output.push(' ');
        for byte in &bytes {
            let _ = write!(output, "{byte:02x}");
        }
        output.push('}');
    }

    /// The data of an image and its media type.
    fn image_bytes(&mut self, url: &str) -> Result<(Vec<u8>, Option<String>), String> {
        if let Some((bytes, media_type)) = decode_image_data_uri(url)? {
            return Ok((bytes, Some(media_type.to_owned())));
        }
        let typed = |asset: &MediaAsset| {
            let by_name = Some(url).filter(|url| !url.starts_with("data:"));
            let media_type = by_name
                .and_then(media_types::of_path)
                .or_else(|| asset.media_type.clone());
            (asset.bytes.to_vec(), media_type)
        };
        let embedded = self
            .document
            .media_references
            .iter()
            .find(|reference| reference.logical_path == url)
            .and_then(|reference| self.document.media.get(&reference.digest));
        if let Some(asset) = embedded {
            return Ok(typed(asset));
        }
        match self.context.resolve(url) {
            // Files with the same data share an asset, and so the type of the first.
            Ok(ResolvedResource::Embedded { asset, .. }) => {
                Ok((asset.bytes.to_vec(), media_types::of_path(url)))
            }
            Ok(ResolvedResource::Remote(_)) => Err("remote resources are not fetched".to_owned()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn table_of_contents(&mut self, document: &Document, options: &FormatOptions) -> String {
        self.block(
            &template::table_of_contents(document, options),
            self.place(),
        )
    }
}

fn paragraph(space_after: usize, place: Place, content: &str) -> String {
    format!(
        "{{\\pard {}\\f0 \\fs{} \\sa{space_after} \\li{} \\fi0 {content}\\par}}\n",
        place.alignment, place.font_size, place.indent
    )
}

/// The paragraph for a list item that has no content of its own.
fn hanging_paragraph(place: Place, content: &str) -> String {
    format!(
        "{{\\pard {}\\f0 \\fs{} \\sa0 \\li{} \\fi-{LIST_INDENT} {content}\\par}}\n",
        place.alignment, place.font_size, place.indent
    )
}

/// Replace the first-line indentation of rendered text with a list label.
fn insert_label(text: &str, label: &str) -> String {
    let Some(start) = text.find("\\fi") else {
        return text.to_owned();
    };
    let value = &text[start + 3..];
    let digits = value.strip_prefix('-').unwrap_or(value);
    let rest = digits.trim_start_matches(|character: char| character.is_ascii_digit());
    if rest.len() == digits.len() {
        return text.to_owned();
    }
    format!("{}\\fi-{LIST_INDENT}{label}{rest}", &text[..start])
}

/// Add space after the paragraph that ends a list.
fn space_at_end(mut text: String) -> String {
    if text.ends_with("\\par}\n") {
        text.truncate(text.len() - "\\par}\n".len());
        text.push_str("\\sa180\\par}\n");
    }
    text
}

/// The right edge of each column, in twips.
fn cell_edges(table: &Table) -> Vec<usize> {
    let count = table.columns.len().max(1);
    let default_widths = table
        .columns
        .iter()
        .all(|column| column.width.is_none_or(|width| width <= 0.0));
    table
        .columns
        .iter()
        .scan(0usize, |edge, column| {
            let width = if default_widths {
                TABLE_WIDTH / count
            } else {
                (column.width.unwrap_or(0.0) * TABLE_WIDTH as f64) as usize
            };
            *edge = edge.saturating_add(width);
            Some(*edge)
        })
        .collect()
}

/// The size to show an image at, in points. A percentage has no page width to
/// refer to here, so it counts as unspecified.
fn display_size(attributes: &Attr, size: ImageSize, pixel_aspect_ratio: f64) -> (f64, f64) {
    let requested = |name: &str| Length::from_attribute(attributes, name).and_then(Length::inches);
    let points = |width: f64, height: f64| (width * POINTS_PER_INCH, height * POINTS_PER_INCH);
    match (requested("width"), requested("height")) {
        (Some(width), Some(height)) => points(width, height),
        (Some(inches), None) => points(inches, inches / pixel_aspect_ratio),
        (None, Some(inches)) => points(inches * pixel_aspect_ratio, inches),
        (None, None) => size.points(),
    }
}

fn list_tables(lists: &[NumberedList]) -> String {
    if lists.is_empty() {
        return String::new();
    }
    let mut definitions = Vec::new();
    let mut overrides = String::new();
    for (index, list) in lists.iter().enumerate() {
        let number = index + 1;
        let style = match list.attributes.map(|attributes| attributes.style) {
            None => 23,
            Some(ListNumberStyle::UpperRoman) => 1,
            Some(ListNumberStyle::LowerRoman) => 2,
            Some(ListNumberStyle::UpperAlpha) => 3,
            Some(ListNumberStyle::LowerAlpha) => 4,
            Some(_) => 0,
        };
        let start = list.attributes.map_or(1, |attributes| attributes.start);
        let mut definition = format!("{{\\list\\listtemplateid{number}");
        for level in 1..=list.depth + 1 {
            let indent = level * LIST_INDENT;
            let _ = write!(
                definition,
                "{{\\listlevel\\levelnfc{style}\\levelnfcn{style}\\leveljc0\\leveljcn0\\levelfollow0\
                 \\levelstartat{start}\\levelindent0{{\\leveltext\\'01\\u8226 ?;}}{{\\levelnumbers;}}\
                 \\fi-{LIST_INDENT}\\li{indent}\\lin{indent} }}"
            );
        }
        let _ = write!(definition, "{{\\listname ;}}\\listid{number}}}");
        definitions.push(definition);
        let _ = write!(
            overrides,
            "{{\\listoverride\\listid{number}\\listoverridecount0\\ls{number}}}"
        );
    }
    format!(
        "{{\\*\\listtable{}\n}}\n{{\\*\\listoverridetable{overrides}}}\n",
        definitions.join("\n")
    )
}

/// The size of data that the name of a PNG or JPEG file does not lead to expect.
pub(crate) fn mislabelled_size(bytes: &[u8], budget: &mut Budget) -> Option<ImageSize> {
    let dpi = if bytes.starts_with(b"RIFF") {
        96.0
    } else if image_size::pdf::is_pdf(bytes) || bytes.starts_with(b"%!PS") {
        72.0
    } else {
        return None;
    };
    let (width, height) = crate::docx::writer::pictures::natural_size(bytes, 96, budget)?;
    Some(ImageSize {
        width: width * dpi / 72.0,
        height: height * dpi / 72.0,
        horizontal_dpi: dpi,
        vertical_dpi: dpi,
    })
}

fn decode_image_data_uri(url: &str) -> Result<Option<(Vec<u8>, &'static str)>, String> {
    let Some(uri) = url.strip_prefix("data:") else {
        return Ok(None);
    };
    let Some((metadata, payload)) = uri.split_once(',') else {
        return Err("malformed data URI".to_owned());
    };
    let mut fields = metadata.split(';');
    let mime = fields.next().unwrap_or_default();
    let media_type = if mime.eq_ignore_ascii_case("image/png") {
        "image/png"
    } else if mime.eq_ignore_ascii_case("image/jpeg") {
        "image/jpeg"
    } else {
        return Ok(None);
    };
    if !fields.any(|field| field.eq_ignore_ascii_case("base64")) {
        return Ok(None);
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|error| format!("invalid image data URI: {error}"))?;
    Ok(Some((bytes, media_type)))
}

fn escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' | '{' | '}' => {
                output.push('\\');
                output.push(character);
            }
            '\t' => output.push_str("\\tab "),
            _ if character.is_ascii() => output.push(character),
            _ => {
                let fallback = match character {
                    '\u{2018}' | '\u{2019}' => "'",
                    '\u{201c}' | '\u{201d}' => "\"",
                    '\u{2013}' | '\u{2014}' => "-",
                    _ => " ?",
                };
                for unit in character.encode_utf16(&mut [0; 2]) {
                    let _ = write!(output, "\\u{unit}{fallback}");
                }
            }
        }
    }
    output
}

fn escape_fallback_text(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' | '{' | '}' => {
                output.push('\\');
                output.push(character);
            }
            '\t' => output.push_str("\\tab "),
            _ => output.push(character),
        }
    }
    output
}

fn escape_link_target(text: &str) -> String {
    escape(text.trim_end_matches('\n')).replace('\n', "\\line\n")
}

/// Code keeps its lines, apart from an empty one at the end.
fn escape_code(text: &str) -> String {
    let text = text.strip_suffix('\n').unwrap_or(text);
    escape(text).replace('\n', "\\line\n")
}

/// The half points of a size such as `11.5pt`.
fn half_points(size: &str) -> Option<u32> {
    let points: f64 = size.trim().strip_suffix("pt")?.trim().parse().ok()?;
    (0.0..=1000.0)
        .contains(&points)
        .then_some((points * 2.0) as u32)
}
