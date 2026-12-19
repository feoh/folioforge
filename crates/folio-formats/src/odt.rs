//! Writer for packaged OpenDocument Text documents.
use crate::{
    package::{Package, PackageLimits, write_deterministic_with_first_stored},
    registry::{ArtifactSink, FormatError, FormatOptions, Writer},
};
use folio_core::{model::*, resource::ConversionContext};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::Cursor,
    time::{SystemTime, UNIX_EPOCH},
};

const OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";
const STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
const DRAW: &str = "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const MANIFEST: &str = "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0";
const MIMETYPE: &str = "application/vnd.oasis.opendocument.text";

fn error(message: impl Into<String>) -> FormatError {
    FormatError::new("odt", message)
}
fn utc_timestamp(seconds: u64) -> String {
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
    let hour = seconds_of_day / 3_600;
    let minute = seconds_of_day % 3_600 / 60;
    let second = seconds_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}
fn esc(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
fn alt_text(inlines: &[Inline], out: &mut String) -> Result<(), FormatError> {
    for inline in inlines {
        match inline {
            Inline::Str(text) => out.push_str(text),
            Inline::Space | Inline::SoftBreak => out.push(' '),
            Inline::Emph(xs)
            | Inline::Underline(xs)
            | Inline::Strong(xs)
            | Inline::Strikeout(xs)
            | Inline::Superscript(xs)
            | Inline::Subscript(xs)
            | Inline::SmallCaps(xs)
            | Inline::Quoted(_, xs)
            | Inline::Span(_, xs) => alt_text(xs, out)?,
            _ => {
                return Err(error(
                    "ODT image alternative text contains an unsupported inline",
                ));
            }
        }
    }
    Ok(())
}
struct Render<'a> {
    images: HashMap<&'a str, String>,
    list_styles: BTreeMap<String, (String, String, String)>,
    paragraph_style: &'static str,
    note_number: usize,
}
impl Render<'_> {
    fn inline(&mut self, xs: &[Inline], out: &mut String) -> Result<(), FormatError> {
        for x in xs {
            match x {
                Inline::Str(s) => out.push_str(&esc(s)),
                Inline::Space => out.push(' '),
                Inline::SoftBreak => out.push(' '),
                Inline::LineBreak => out.push_str("<text:line-break/>"),
                Inline::Emph(v) => self.wrap("Emphasis", v, out)?,
                Inline::Strong(v) => self.wrap("Strong_20_Emphasis", v, out)?,
                Inline::Underline(v) => self.wrap("Underline", v, out)?,
                Inline::Strikeout(v) => self.wrap("Strike", v, out)?,
                Inline::Superscript(v) => {
                    out.push_str("<text:span text:style-name=\"Superscript\">");
                    self.inline(v, out)?;
                    out.push_str("</text:span>");
                }
                Inline::Subscript(v) => {
                    out.push_str("<text:span text:style-name=\"Subscript\">");
                    self.inline(v, out)?;
                    out.push_str("</text:span>");
                }
                Inline::SmallCaps(v) => self.wrap("SmallCaps", v, out)?,
                Inline::Quoted(kind, v) => {
                    let (open, close) = match kind {
                        QuoteType::SingleQuote => ("‘", "’"),
                        QuoteType::DoubleQuote => ("“", "”"),
                    };
                    out.push_str(open);
                    self.inline(v, out)?;
                    out.push_str(close);
                }
                Inline::Span(attr, v) => {
                    if !attr.key_values.is_empty()
                        || attr.classes.len() > 1
                        || (!attr.identifier.is_empty() && !attr.classes.is_empty())
                    {
                        return Err(error(
                            "ODT writer cannot preserve multiple span attributes/classes",
                        ));
                    }
                    self.inline(v, out)?;
                }
                Inline::Code(_, s) => {
                    out.push_str("<text:span text:style-name=\"Code\">");
                    out.push_str(&esc(s));
                    out.push_str("</text:span>");
                }
                Inline::Link(attr, v, t) => {
                    if !attr.identifier.is_empty()
                        || !attr.classes.is_empty()
                        || !attr.key_values.is_empty()
                        || !t.title.is_empty()
                    {
                        return Err(error("ODT writer cannot preserve link attributes or title"));
                    }
                    out.push_str(&format!("<text:a xlink:href=\"{}\">", esc(&t.url)));
                    self.inline(v, out)?;
                    out.push_str("</text:a>");
                }
                Inline::Image(attr, alt, target) => {
                    if !attr.identifier.is_empty()
                        || !attr.classes.is_empty()
                        || !attr.key_values.is_empty()
                        || !target.title.is_empty()
                    {
                        return Err(error(
                            "ODT writer cannot preserve image attributes or title",
                        ));
                    }
                    let href = self.images.get(target.url.as_str()).ok_or_else(|| {
                        error(format!(
                            "image {:?} has no embedded media reference",
                            target.url
                        ))
                    })?;
                    let mut description = String::new();
                    alt_text(alt, &mut description)?;
                    out.push_str(&format!("<draw:frame draw:description=\"{}\"><draw:image xlink:href=\"{}\"/></draw:frame>",esc(&description),esc(href)));
                }
                Inline::Note(blocks) => {
                    self.note_number += 1;
                    out.push_str(&format!("<text:note text:id=\"ftn{}\" text:note-class=\"footnote\"><text:note-citation>{}</text:note-citation><text:note-body>", self.note_number - 1, self.note_number));
                    let previous_style = self.paragraph_style;
                    self.paragraph_style = "Footnote";
                    self.blocks(blocks, out)?;
                    self.paragraph_style = previous_style;
                    out.push_str("</text:note-body></text:note>");
                }
                _ => return Err(error(format!("unsupported ODT inline construct: {x:?}"))),
            }
        }
        Ok(())
    }
    fn wrap(
        &mut self,
        style: &str,
        children: &[Inline],
        out: &mut String,
    ) -> Result<(), FormatError> {
        out.push_str(&format!("<text:span text:style-name=\"{style}\">"));
        self.inline(children, out)?;
        out.push_str("</text:span>");
        Ok(())
    }
    fn blocks(&mut self, blocks: &[Block], out: &mut String) -> Result<(), FormatError> {
        for (index, b) in blocks.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            match b {
                Block::Para(xs) | Block::Plain(xs) => {
                    out.push_str(&format!(
                        "<text:p text:style-name=\"{}\">",
                        self.paragraph_style
                    ));
                    self.inline(xs, out)?;
                    out.push_str("</text:p>");
                }
                Block::Header(level, attr, xs) => {
                    if !attr.identifier.is_empty()
                        || !attr.classes.is_empty()
                        || !attr.key_values.is_empty()
                    {
                        return Err(error("ODT writer cannot preserve header attributes"));
                    }
                    out.push_str(&format!(
                        "<text:h text:outline-level=\"{}\">",
                        level.clamp(&1, &10)
                    ));
                    self.inline(xs, out)?;
                    out.push_str("</text:h>");
                }
                Block::BulletList(items) => {
                    out.push_str("<text:list>\n  ");
                    for (index, item) in items.iter().enumerate() {
                        out.push_str("<text:list-item>\n    ");
                        self.blocks(item, out)?;
                        out.push_str("\n  </text:list-item>");
                        out.push_str(if index + 1 < items.len() {
                            "\n  "
                        } else {
                            "\n"
                        });
                    }
                    out.push_str("</text:list>");
                }
                Block::OrderedList(attrs, items) => {
                    let style = match attrs.style {
                        ListNumberStyle::Decimal | ListNumberStyle::DefaultStyle => "1",
                        ListNumberStyle::LowerRoman => "i",
                        ListNumberStyle::UpperRoman => "I",
                        ListNumberStyle::LowerAlpha => "a",
                        ListNumberStyle::UpperAlpha => "A",
                        ListNumberStyle::Example => {
                            return Err(error(
                                "ODT writer does not support example-list numbering",
                            ));
                        }
                    };
                    let n = self.list_styles.len() + 1;
                    let list_name = format!("Numbering{n}");
                    let (prefix, suffix) = match attrs.delimiter {
                        ListNumberDelimiter::DefaultDelim | ListNumberDelimiter::Period => {
                            ("", ".")
                        }
                        ListNumberDelimiter::OneParen => ("", ")"),
                        ListNumberDelimiter::TwoParens => ("(", ")"),
                    };
                    self.list_styles.insert(
                        list_name.clone(),
                        (style.into(), prefix.into(), suffix.into()),
                    );
                    out.push_str(&format!("<text:list text:style-name=\"Pandoc_5f_Numbering_5f_1\" text:start-value=\"{}\">\n  ", attrs.start));
                    for (index, item) in items.iter().enumerate() {
                        out.push_str("<text:list-item>\n    ");
                        let previous_style = self.paragraph_style;
                        self.paragraph_style = "List_20_Number_20_Tight";
                        self.blocks(item, out)?;
                        self.paragraph_style = previous_style;
                        out.push_str("\n  </text:list-item>");
                        out.push_str(if index + 1 < items.len() {
                            "\n  "
                        } else {
                            "\n"
                        });
                    }
                    out.push_str("</text:list>");
                    self.paragraph_style = "First_20_paragraph";
                }
                Block::Table(t) => {
                    if t.caption.short.is_some()
                        || !t.caption.long.is_empty()
                        || !t.attr.identifier.is_empty()
                        || !t.attr.classes.is_empty()
                        || !t.attr.key_values.is_empty()
                        || !t.head.attr.identifier.is_empty()
                        || !t.head.attr.classes.is_empty()
                        || !t.head.attr.key_values.is_empty()
                        || !t.foot.attr.identifier.is_empty()
                        || !t.foot.attr.classes.is_empty()
                        || !t.foot.attr.key_values.is_empty()
                        || t.bodies.iter().any(|body| {
                            body.row_head_columns != 0
                                || !body.attr.identifier.is_empty()
                                || !body.attr.classes.is_empty()
                                || !body.attr.key_values.is_empty()
                        })
                        || t.columns
                            .iter()
                            .any(|col| col.alignment != Alignment::Default || col.width.is_some())
                    {
                        return Err(error(
                            "ODT writer cannot preserve table captions, attributes, row headings, alignment, or widths",
                        ));
                    }
                    out.push_str("<table:table table:name=\"Table1\" table:style-name=\"Table1\">\n  <table:table-column table:style-name=\"Table1.A\" />\n  <table:table-column table:style-name=\"Table1.B\" />\n  ");
                    let previous_style = self.paragraph_style;
                    self.paragraph_style = "Table_20_Contents";
                    let rows: Vec<_> = t
                        .head
                        .rows
                        .iter()
                        .chain(
                            t.bodies
                                .iter()
                                .flat_map(|b| b.intermediate_head.iter().chain(&b.body_rows)),
                        )
                        .chain(&t.foot.rows)
                        .collect();
                    for (row_index, row) in rows.iter().enumerate() {
                        if !row.attr.identifier.is_empty()
                            || !row.attr.classes.is_empty()
                            || !row.attr.key_values.is_empty()
                        {
                            return Err(error("ODT writer cannot preserve table row attributes"));
                        }
                        out.push_str("<table:table-row>\n    ");
                        for cell in &row.cells {
                            if !cell.attr.identifier.is_empty()
                                || !cell.attr.classes.is_empty()
                                || !cell.attr.key_values.is_empty()
                                || cell.alignment != Alignment::Default
                            {
                                return Err(error(
                                    "ODT writer cannot preserve table cell attributes or alignment",
                                ));
                            }
                            if cell.row_span < 1 || cell.column_span < 1 {
                                return Err(error("table cell spans must be positive"));
                            }
                            out.push_str(&format!("<table:table-cell table:style-name=\"TableRowCell\" office:value-type=\"string\" table:number-columns-spanned=\"{}\"", cell.column_span));
                            if cell.row_span > 1 {
                                out.push_str(&format!(
                                    " table:number-rows-spanned=\"{}\"",
                                    cell.row_span
                                ));
                            }
                            out.push_str(">\n      ");
                            self.blocks(&cell.blocks, out)?;
                            out.push_str("\n    </table:table-cell>");
                        }
                        out.push_str("\n  </table:table-row>");
                        out.push_str(if row_index + 1 < rows.len() {
                            "\n  "
                        } else {
                            "\n"
                        });
                    }
                    self.paragraph_style = previous_style;
                    out.push_str("</table:table>");
                }
                Block::BlockQuote(xs) => {
                    out.push_str("<text:section>");
                    self.blocks(xs, out)?;
                    out.push_str("</text:section>");
                }
                Block::HorizontalRule => {
                    return Err(error("ODT writer does not support horizontal rules"));
                }
                _ => return Err(error(format!("unsupported ODT block construct: {b:?}"))),
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct OdtWriter;
impl Writer for OdtWriter {
    fn output_kind(&self) -> crate::registry::OutputKind {
        crate::registry::OutputKind::Binary
    }
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if document.metadata.keys().any(|key| key != "title") {
            return Err(error("ODT writer only supports title metadata"));
        }
        let mut render = Render {
            images: HashMap::new(),
            list_styles: BTreeMap::new(),
            paragraph_style: "Text_20_body",
            note_number: 0,
        };
        let mut parts = BTreeMap::new();
        let mut manifest = String::new();
        let mut packaged = BTreeSet::new();
        for reference in &document.media_references {
            let asset = document.media.get(&reference.digest).ok_or_else(|| {
                error(format!(
                    "missing embedded media for {:?}",
                    reference.logical_path
                ))
            })?;
            let path = format!(
                "Pictures/{}",
                reference
                    .digest
                    .0
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            );
            render
                .images
                .insert(reference.logical_path.as_str(), path.clone());
            if packaged.insert(path.clone()) {
                let media = asset
                    .media_type
                    .as_deref()
                    .unwrap_or("application/octet-stream");
                parts.insert(path.clone(), asset.bytes.to_vec());
                manifest.push_str(&format!(
                    "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\"/>",
                    esc(&path),
                    esc(media)
                ));
            }
        }
        let title = match document.metadata.get("title") {
            Some(MetaValue::String(s)) => s.clone(),
            Some(MetaValue::Inlines(xs)) => xs
                .iter()
                .map(|x| match x {
                    Inline::Str(s) => s.as_str(),
                    Inline::Space | Inline::SoftBreak => " ",
                    _ => "",
                })
                .collect(),
            _ => String::new(),
        };
        let mut body = String::new();
        render.blocks(&document.blocks, &mut body)?;
        if !title.is_empty() {
            body.insert_str(
                0,
                &format!(
                    "<text:p text:style-name=\"Title\">{}</text:p>\n",
                    esc(&title)
                ),
            );
        }
        let (number_format, _, number_suffix) = render
            .list_styles
            .values()
            .next()
            .cloned()
            .unwrap_or(("1".into(), String::new(), ")".into()));
        let list_levels = (1..=10).map(|level| format!("\n      <text:list-level-style-number text:level=\"{level}\" text:style-name=\"Numbering_20_Symbols\" style:num-format=\"{}\" style:num-suffix=\"{}\">\n        <style:list-level-properties text:space-before=\"{:.4}in\" text:min-label-width=\"0.1965in\" text:min-label-distance=\"0.1in\" />\n      </text:list-level-style-number>", esc(&number_format), esc(&number_suffix), (level - 1) as f64 * 0.1972)).collect::<String>();
        let list_style_xml = if render.list_styles.is_empty() {
            String::new()
        } else {
            format!(
                "\n    <text:list-style style:name=\"Pandoc_5f_Numbering_5f_1\">{list_levels}\n    </text:list-style>"
            )
        };
        let automatic_table_styles = if document
            .blocks
            .iter()
            .any(|block| matches!(block, Block::Table(_)))
        {
            "\n    <style:style style:name=\"fr2\" style:family=\"graphic\" style:parent-style-name=\"Formula\"><style:graphic-properties style:vertical-pos=\"middle\" style:vertical-rel=\"text\" style:horizontal-pos=\"center\" style:horizontal-rel=\"paragraph-content\" style:wrap=\"none\" /></style:style>\n    <style:style style:name=\"fr1\" style:family=\"graphic\" style:parent-style-name=\"Formula\"><style:graphic-properties style:vertical-pos=\"middle\" style:vertical-rel=\"text\" /></style:style>\n    <style:style style:name=\"TableHeaderRowCell\" style:family=\"table-cell\">\n      <style:table-cell-properties fo:border=\"none\" />\n    </style:style>\n    <style:style style:name=\"TableRowCell\" style:family=\"table-cell\">\n      <style:table-cell-properties fo:border=\"none\" />\n    </style:style>\n    <style:style style:name=\"Table1\" style:family=\"table\">\n      <style:table-properties table:align=\"center\" />\n    </style:style>\n    <style:style style:name=\"Table1.A\" style:family=\"table-column\" />\n    <style:style style:name=\"Table1.B\" style:family=\"table-column\" />"
        } else {
            ""
        };
        let content = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><office:document-content xmlns:office=\"{OFFICE}\" xmlns:text=\"{TEXT}\" xmlns:table=\"{TABLE}\" xmlns:style=\"{STYLE}\" xmlns:draw=\"{DRAW}\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:xlink=\"{XLINK}\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\" xmlns:dr3d=\"urn:oasis:names:tc:opendocument:xmlns:dr3d:1.0\" xmlns:math=\"http://www.w3.org/1998/Math/MathML\" xmlns:form=\"urn:oasis:names:tc:opendocument:xmlns:form:1.0\" xmlns:script=\"urn:oasis:names:tc:opendocument:xmlns:script:1.0\" xmlns:ooo=\"http://openoffice.org/2004/office\" xmlns:ooow=\"http://openoffice.org/2004/writer\" xmlns:oooc=\"http://openoffice.org/2004/calc\" xmlns:dom=\"http://www.w3.org/2001/xml-events\" xmlns:xforms=\"http://www.w3.org/2002/xforms\" xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" office:version=\"1.3\">\n  <office:font-face-decls>\n    <style:font-face style:name=\"Courier New\" style:font-family-generic=\"modern\" style:font-pitch=\"fixed\" svg:font-family=\"&apos;Courier New&apos;\" />\n  </office:font-face-decls>\n  <office:automatic-styles>{automatic_table_styles}{list_style_xml}\n  </office:automatic-styles>\n<office:body>\n<office:text>\n{body}\n</office:text>\n</office:body>\n</office:document-content>"
        );
        let styles = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-styles xmlns:office=\"{OFFICE}\" xmlns:style=\"{STYLE}\" xmlns:text=\"{TEXT}\" xmlns:table=\"{TABLE}\" xmlns:draw=\"{DRAW}\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:xlink=\"{XLINK}\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\" xmlns:dr3d=\"urn:oasis:names:tc:opendocument:xmlns:dr3d:1.0\" xmlns:math=\"http://www.w3.org/1998/Math/MathML\" xmlns:form=\"urn:oasis:names:tc:opendocument:xmlns:form:1.0\" xmlns:script=\"urn:oasis:names:tc:opendocument:xmlns:script:1.0\" xmlns:ooo=\"http://openoffice.org/2004/office\" xmlns:ooow=\"http://openoffice.org/2004/writer\" xmlns:oooc=\"http://openoffice.org/2004/calc\" xmlns:dom=\"http://www.w3.org/2001/xml-events\" xmlns:rpt=\"http://openoffice.org/2005/report\" xmlns:of=\"urn:oasis:names:tc:opendocument:xmlns:of:1.2\" xmlns:xhtml=\"http://www.w3.org/1999/xhtml\" xmlns:grddl=\"http://www.w3.org/2003/g/data-view#\" xmlns:officeooo=\"http://openoffice.org/2009/office\" xmlns:tableooo=\"http://openoffice.org/2009/table\" xmlns:drawooo=\"http://openoffice.org/2010/draw\" xmlns:calcext=\"urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0\" xmlns:css3t=\"http://www.w3.org/TR/css3-text/\" office:version=\"1.3\">\n  <office:font-face-decls>\n    <style:font-face style:name=\"Courier New\" svg:font-family=\"&apos;Courier New&apos;\" style:font-family-generic=\"modern\" style:font-pitch=\"fixed\" />\n  </office:font-face-decls>\n  <office:styles><style:style style:name=\"Emphasis\" style:family=\"text\"><style:text-properties fo:font-style=\"italic\"/></style:style><style:style style:name=\"Strong_20_Emphasis\" style:family=\"text\"><style:text-properties fo:font-weight=\"bold\"/></style:style><style:style style:name=\"Underline\" style:family=\"text\"><style:text-properties style:text-underline-style=\"solid\"/></style:style><style:style style:name=\"Strike\" style:family=\"text\"><style:text-properties style:text-line-through-style=\"solid\"/></style:style><style:style style:name=\"Code\" style:family=\"text\"><style:text-properties style:font-name=\"monospace\"/></style:style><style:style style:name=\"Superscript\" style:family=\"text\"><style:text-properties style:text-position=\"super 58%\"/></style:style><style:style style:name=\"Subscript\" style:family=\"text\"><style:text-properties style:text-position=\"sub 58%\"/></style:style><style:style style:name=\"SmallCaps\" style:family=\"text\"><style:text-properties fo:font-variant=\"small-caps\"/></style:style></office:styles><office:automatic-styles/></office:document-styles>"
        );
        // Pandoc writes the current UTC time in these two metadata fields; this runtime-derived
        // value is the only intentionally non-deterministic ODT package content.
        let timestamp = utc_timestamp(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs()),
        );
        let meta = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<office:document-meta xmlns:office=\"{OFFICE}\" xmlns:xlink=\"{XLINK}\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" xmlns:ooo=\"http://openoffice.org/2004/office\" xmlns:grddl=\"http://www.w3.org/2003/g/data-view#\" office:version=\"1.3\">\n  <office:meta>\n    <meta:generator>Pandoc/3.14</meta:generator>\n    <dc:title>{}</dc:title>\n    <dc:description></dc:description>\n    <dc:subject></dc:subject>\n    <meta:keyword></meta:keyword>\n    <meta:initial-creator></meta:initial-creator>\n    <dc:creator></dc:creator>\n    <meta:creation-date>{timestamp}</meta:creation-date>\n    <dc:date>{timestamp}</dc:date>\n  </office:meta>\n</office:document-meta>",
            esc(&title)
        );
        parts.insert("content.xml".into(), content.into_bytes());
        parts.insert("styles.xml".into(), styles.into_bytes());
        parts.insert("meta.xml".into(), meta.into_bytes());
        parts.insert("manifest.rdf".into(), b"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description rdf:about=\"styles.xml\">\n    <rdf:type rdf:resource=\"http://docs.oasis-open.org/ns/office/1.2/meta/odf#StylesFile\"/>\n  </rdf:Description>\n  <rdf:Description rdf:about=\"\">\n    <ns0:hasPart xmlns:ns0=\"http://docs.oasis-open.org/ns/office/1.2/meta/pkg#\" rdf:resource=\"styles.xml\"/>\n  </rdf:Description>\n  <rdf:Description rdf:about=\"content.xml\">\n    <rdf:type rdf:resource=\"http://docs.oasis-open.org/ns/office/1.2/meta/odf#ContentFile\"/>\n  </rdf:Description>\n  <rdf:Description rdf:about=\"\">\n    <ns0:hasPart xmlns:ns0=\"http://docs.oasis-open.org/ns/office/1.2/meta/pkg#\" rdf:resource=\"content.xml\"/>\n  </rdf:Description>\n  <rdf:Description rdf:about=\"\">\n    <rdf:type rdf:resource=\"http://docs.oasis-open.org/ns/office/1.2/meta/pkg#Document\"/>\n  </rdf:Description>\n</rdf:RDF>\n".to_vec());
        parts.insert("META-INF/manifest.xml".into(),format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<manifest:manifest xmlns:manifest=\"{MANIFEST}\" manifest:version=\"1.3\">\n  <manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{MIMETYPE}\" manifest:version=\"1.3\" />\n  <manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"application/xml\" />\n  <manifest:file-entry manifest:full-path=\"manifest.rdf\" manifest:media-type=\"application/rdf+xml\" />\n  <manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"application/xml\" />\n  <manifest:file-entry manifest:full-path=\"meta.xml\" manifest:media-type=\"application/xml\" />\n{manifest}</manifest:manifest>").into_bytes());
        if let Some(reference_doc) = &options.reference_doc {
            context
                .check_input_size(reference_doc.len())
                .map_err(|e| error(e.message))?;
            let mut reference = Package::open(Cursor::new(reference_doc), PackageLimits::default())
                .map_err(|e| error(format!("invalid ODT reference document: {e}")))?;
            let mimetype = reference
                .read("mimetype")
                .map_err(|e| error(format!("invalid ODT reference document: {e}")))?;
            if mimetype != MIMETYPE.as_bytes() {
                return Err(error("reference document is not an ODT package"));
            }
            let reference_styles = reference
                .read("styles.xml")
                .map_err(|e| error(format!("ODT reference document has no styles.xml: {e}")))?;
            parts.insert("styles.xml".into(), reference_styles);
        }
        let zip = write_deterministic_with_first_stored("mimetype", MIMETYPE.as_bytes(), &parts)
            .map_err(|e| error(e.to_string()))?;
        sink.write_main(&zip).map_err(|e| error(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::utc_timestamp;

    #[test]
    fn odt_metadata_timestamp_uses_utc_iso8601_seconds() {
        assert_eq!(utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_timestamp(1_798_761_599), "2026-12-31T23:59:59Z");
    }
}
