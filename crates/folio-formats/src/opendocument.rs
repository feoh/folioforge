//! Namespace-aware OpenDocument content mapping shared by flat XML and ODT readers.
//!
//! Page layout, drawings other than images and tracked changes are not modeled.
mod reader;
mod styles;
mod xml;

pub use reader::OpenDocumentReader;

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

fn fail(s: impl Into<String>) -> FormatError {
    FormatError::new("opendocument", s)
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
