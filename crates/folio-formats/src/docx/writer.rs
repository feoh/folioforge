//! Bounded Document-to-DOCX output using the shared OPC and Word part helpers.
use crate::{
    package::{Package, PackageError, PackageLimits, write_deterministic},
    registry::{ArtifactSink, FormatError, FormatOptions, OutputKind, Writer},
};
use folio_core::{
    model::{Attr, Block, Document, Inline},
    resource::ConversionContext,
};
use std::{
    collections::BTreeMap,
    io::Cursor,
    time::{SystemTime, UNIX_EPOCH},
};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

/// Writer for the ordinary, explicitly supported WordprocessingML subset.
pub struct DocxWriter;

impl Writer for DocxWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let bytes = encode(document, options.reference_doc.as_deref())
            .map_err(|e| FormatError::new("docx", e.to_string()))?;
        sink.write_main(&bytes)
            .map_err(|e| FormatError::new("docx", format!("failed writing output: {e}")))
    }

    fn output_kind(&self) -> OutputKind {
        OutputKind::Binary
    }
}

#[derive(Debug)]
pub(super) enum Error {
    Unsupported(&'static str),
    Package(PackageError),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(shape) => write!(f, "unsupported DOCX AST shape: {shape}"),
            Self::Package(error) => error.fmt(f),
        }
    }
}
impl From<PackageError> for Error {
    fn from(value: PackageError) -> Self {
        Self::Package(value)
    }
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
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds_of_day / 3_600,
        seconds_of_day % 3_600 / 60,
        seconds_of_day % 60
    )
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn inlines(input: &[Inline], out: &mut String) -> Result<(), Error> {
    inline_runs(input, out, RunProperties::default())
}

#[derive(Clone, Copy, Default)]
struct RunProperties {
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    vertical: Option<&'static str>,
}

impl RunProperties {
    fn to_xml(self) -> String {
        let mut xml = String::new();
        if self.bold {
            xml.push_str("<w:b/><w:bCs/>");
        }
        if self.italic {
            xml.push_str("<w:i/><w:iCs/>");
        }
        if self.strike {
            xml.push_str("<w:strike/>");
        }
        if self.underline {
            xml.push_str("<w:u w:val=\"single\"/>");
        }
        if let Some(vertical) = self.vertical {
            xml.push_str(&format!("<w:vertAlign w:val=\"{vertical}\"/>"));
        }
        xml
    }
}

fn styled_run(out: &mut String, properties: RunProperties, content: &str) {
    let properties = properties.to_xml();
    out.push_str("<w:r>");
    if !properties.is_empty() {
        out.push_str("<w:rPr>");
        out.push_str(&properties);
        out.push_str("</w:rPr>");
    }
    out.push_str(content);
    out.push_str("</w:r>");
}

fn inline_runs(
    input: &[Inline],
    out: &mut String,
    mut properties: RunProperties,
) -> Result<(), Error> {
    for item in input {
        match item {
            Inline::Str(s) => styled_run(
                out,
                properties,
                &format!("<w:t xml:space=\"preserve\">{}</w:t>", esc(s)),
            ),
            Inline::Space => styled_run(out, properties, "<w:t xml:space=\"preserve\"> </w:t>"),
            Inline::SoftBreak => out.push_str("<w:r><w:br/></w:r>"),
            Inline::LineBreak => out.push_str("<w:r><w:br w:type=\"textWrapping\"/></w:r>"),
            Inline::Emph(xs) => {
                properties.italic = true;
                inline_runs(xs, out, properties)?;
            }
            Inline::Strong(xs) => {
                properties.bold = true;
                inline_runs(xs, out, properties)?;
            }
            Inline::Strikeout(xs) => {
                properties.strike = true;
                inline_runs(xs, out, properties)?;
            }
            Inline::Underline(xs) => {
                properties.underline = true;
                inline_runs(xs, out, properties)?;
            }
            Inline::Code(_, s) => out.push_str(&format!("<w:r><w:rPr><w:rStyle w:val=\"VerbatimChar\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>", esc(s))),
            Inline::Superscript(xs) => {
                properties.vertical = Some("superscript");
                inline_runs(xs, out, properties)?;
            }
            Inline::Subscript(xs) => {
                properties.vertical = Some("subscript");
                inline_runs(xs, out, properties)?;
            }
            Inline::Span(attr, xs) if attr_is_empty(attr) => inline_runs(xs, out, properties)?,
            Inline::Span(..) => return Err(Error::Unsupported("attributed span")),
            Inline::Quoted(_, xs) => inline_runs(xs, out, properties)?,
            Inline::Link(_, label, target) if target.url.starts_with('#') => {
                let anchor = format!("_{}", &target.url[1..]);
                out.push_str(&format!("<w:hyperlink w:anchor=\"{}\">", esc(&anchor)));
                inline_runs(label, out, properties)?;
                out.push_str("</w:hyperlink>");
            }
            Inline::Link(..) => return Err(Error::Unsupported("external link targets (relationships not yet supported)")),
            Inline::Image(..) => return Err(Error::Unsupported("Image (media relationships not yet supported)")),
            Inline::Note(..) => return Err(Error::Unsupported("Note (footnotes not yet supported)")),
            Inline::SmallCaps(_) | Inline::Cite(..) | Inline::Math(..) | Inline::RawInline(..) => return Err(Error::Unsupported("inline constructor")),
        }
    }
    Ok(())
}

fn attr_is_empty(attr: &Attr) -> bool {
    attr.identifier.is_empty() && attr.classes.is_empty() && attr.key_values.is_empty()
}

fn paragraph(
    xs: &[Inline],
    out: &mut String,
    style: Option<&str>,
    bookmark: Option<(&str, u32)>,
) -> Result<(), Error> {
    out.push_str("<w:p>");
    if let Some(style) = style {
        out.push_str(&format!(
            "<w:pPr><w:pStyle w:val=\"{}\"/></w:pPr>",
            esc(style)
        ));
    }
    if let Some((name, id)) = bookmark {
        let name = format!("_{name}");
        out.push_str(&format!(
            "<w:bookmarkStart w:id=\"{id}\" w:name=\"{}\"/>",
            esc(&name)
        ));
    }
    inlines(xs, out)?;
    if let Some((_, id)) = bookmark {
        out.push_str(&format!("<w:bookmarkEnd w:id=\"{id}\"/>"));
    }
    out.push_str("</w:p>");
    Ok(())
}
fn blocks(
    items: &[Block],
    out: &mut String,
    next_num: &mut u32,
    numbering: &mut String,
    next_bookmark: &mut u32,
) -> Result<(), Error> {
    for block in items {
        match block {
            Block::Plain(xs) | Block::Para(xs) => paragraph(xs, out, None, None)?,
            Block::Header(level, attr, xs)
                if (1..=6).contains(level)
                    && attr.classes.is_empty()
                    && attr.key_values.is_empty() =>
            {
                let bookmark = if attr.identifier.is_empty() {
                    None
                } else {
                    let id = *next_bookmark;
                    *next_bookmark += 1;
                    Some((attr.identifier.as_str(), id))
                };
                paragraph(xs, out, Some(&format!("Heading{level}")), bookmark)?;
            }
            Block::Header(level, _, _) if !(1..=6).contains(level) => {
                return Err(Error::Unsupported("heading level outside 1..=6"));
            }
            Block::Header(..) => return Err(Error::Unsupported("attributed heading")),
            Block::HorizontalRule => out.push_str("<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\"/></w:pBdr></w:pPr></w:p>"),
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                let ordered = matches!(block, Block::OrderedList(..));
                let id = *next_num; *next_num += 1;
                let fmt = if ordered {
                    let Block::OrderedList(attributes, _) = block else { unreachable!() };
                    use folio_core::model::{ListNumberDelimiter, ListNumberStyle};
                    if !matches!(attributes.delimiter, ListNumberDelimiter::DefaultDelim | ListNumberDelimiter::Period) {
                        return Err(Error::Unsupported("ordered-list delimiter"));
                    }
                    match attributes.style {
                        ListNumberStyle::DefaultStyle | ListNumberStyle::Decimal => "decimal",
                        ListNumberStyle::LowerAlpha => "lowerLetter",
                        ListNumberStyle::UpperAlpha => "upperLetter",
                        ListNumberStyle::LowerRoman => "lowerRoman",
                        ListNumberStyle::UpperRoman => "upperRoman",
                        ListNumberStyle::Example => return Err(Error::Unsupported("example-list numbering")),
                    }
                } else { "bullet" };
                let start = match block {
                    Block::OrderedList(attributes, _) if attributes.start > 0 => attributes.start,
                    Block::OrderedList(..) => return Err(Error::Unsupported("ordered-list start below one")),
                    _ => 1,
                };
                numbering.push_str(&format!("<w:abstractNum w:abstractNumId=\"{id}\"><w:multiLevelType w:val=\"multilevel\"/>"));
                for level in 0..9 { let text = if fmt == "bullet" { "•" } else { "%1." }; numbering.push_str(&format!("<w:lvl w:ilvl=\"{level}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{fmt}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/></w:lvl>")); }
                numbering.push_str(&format!("</w:abstractNum><w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{id}\"/>{}</w:num>", if start == 1 { String::new() } else { format!("<w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"{start}\"/></w:lvlOverride>") }));
                for item in items {
                    out.push_str(&format!("<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{id}\"/></w:numPr></w:pPr>"));
                    for b in item { match b { Block::Plain(xs) | Block::Para(xs) => inlines(xs, out)?, _ => return Err(Error::Unsupported("nested or non-paragraph list item content")) } }
                    out.push_str("</w:p>");
                }
            }
            Block::BlockQuote(xs) => { out.push_str("<w:p><w:pPr><w:pStyle w:val=\"Quote\"/></w:pPr></w:p>"); blocks(xs, out, next_num, numbering, next_bookmark)?; }
            Block::Div(_, xs) => blocks(xs, out, next_num, numbering, next_bookmark)?,
            Block::Table(_) => return Err(Error::Unsupported("Table (writer table mapping not yet supported)")),
            Block::LineBlock(_) | Block::CodeBlock(..) | Block::RawBlock(..) | Block::DefinitionList(..) | Block::Figure(..) => return Err(Error::Unsupported("block constructor")),
        }
    }
    Ok(())
}

pub(super) fn encode(document: &Document, reference_doc: Option<&[u8]>) -> Result<Vec<u8>, Error> {
    if !document.metadata.is_empty() {
        return Err(Error::Unsupported("document metadata"));
    }
    if !document.media_references.is_empty() || !document.media.is_empty() {
        return Err(Error::Unsupported("document media"));
    }
    let mut body = String::new();
    let mut numbering = String::new();
    let mut next_num = 1;
    let mut next_bookmark = 0;
    blocks(
        &document.blocks,
        &mut body,
        &mut next_num,
        &mut numbering,
        &mut next_bookmark,
    )?;
    let mut members = BTreeMap::new();
    let content_types = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="{CT}"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="odttf" ContentType="application/vnd.openxmlformats-officedocument.obfuscatedFont"/><Override PartName="/word/webSettings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.webSettings+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/><Override PartName="/word/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/><Override PartName="/word/fontTable.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/custom.xml" ContentType="application/vnd.openxmlformats-officedocument.custom-properties+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/><Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/></Types>"#
    );
    members.insert("[Content_Types].xml".into(), content_types.into_bytes());
    members.insert("_rels/.rels".into(), format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/><Relationship Id="rId4" Type="{R}/extended-properties" Target="docProps/app.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/><Relationship Id="rId5" Type="{R}/custom-properties" Target="docProps/custom.xml"/></Relationships>"#).into_bytes());
    members.insert("word/_rels/document.xml.rels".into(), format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL}"><Relationship Type="{R}/numbering" Id="rId8" Target="numbering.xml"/><Relationship Type="{R}/styles" Id="rId7" Target="styles.xml"/><Relationship Type="{R}/settings" Id="rId6" Target="settings.xml"/><Relationship Type="{R}/webSettings" Id="rId5" Target="webSettings.xml"/><Relationship Type="{R}/fontTable" Id="rId4" Target="fontTable.xml"/><Relationship Type="{R}/theme" Id="rId3" Target="theme/theme1.xml"/><Relationship Type="{R}/footnotes" Id="rId2" Target="footnotes.xml"/><Relationship Type="{R}/comments" Id="rId1" Target="comments.xml"/></Relationships>"#).into_bytes());
    members.insert("word/document.xml".into(), format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>{body}<w:sectPr/></w:body></w:document>"#).into_bytes());
    members.insert("word/styles.xml".into(), format!(r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Quote"><w:basedOn w:val="Normal"/><w:name w:val="Quote"/></w:style><w:style w:type="character" w:styleId="VerbatimChar"><w:name w:val="Verbatim Char"/></w:style>{}</w:styles>"#, (1..=6).map(|n| format!("<w:style w:type=\"paragraph\" w:styleId=\"Heading{n}\"><w:basedOn w:val=\"Normal\"/><w:name w:val=\"heading {n}\"/></w:style>")).collect::<String>()).into_bytes());
    members.insert(
        "word/numbering.xml".into(),
        format!(r#"<w:numbering xmlns:w="{W}">{numbering}</w:numbering>"#).into_bytes(),
    );
    members.insert("word/webSettings.xml".into(), format!(r#"<w:webSettings xmlns:w="{W}"><w:allowPNG/><w:doNotSaveAsSingleFile/></w:webSettings>"#).into_bytes());
    members.insert("word/settings.xml".into(), format!(r#"<w:settings xmlns:w="{W}"><w:zoom w:percent="100"/><w:defaultTabStop w:val="720"/></w:settings>"#).into_bytes());
    members.insert("word/theme/theme1.xml".into(), br#"<?xml version="1.0" encoding="UTF-8"?><a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Folioforge"><a:themeElements><a:clrScheme name="Folioforge"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="Folioforge"><a:majorFont><a:latin typeface="Calibri"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme><a:fmtScheme name="Folioforge"><a:fillStyleLst/><a:lnStyleLst/><a:effectStyleLst/><a:bgFillStyleLst/></a:fmtScheme></a:themeElements></a:theme>"#.to_vec());
    members.insert(
        "word/fontTable.xml".into(),
        format!(r#"<w:fonts xmlns:w="{W}"><w:font w:name="Calibri"/></w:fonts>"#).into_bytes(),
    );
    members.insert(
        "word/comments.xml".into(),
        format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:comments xmlns:w="{W}" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:r="{R}" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:w10="urn:schemas-microsoft-com:office:word" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"/>"#).into_bytes(),
    );
    members.insert("word/footnotes.xml".into(), format!(r#"<w:footnotes xmlns:w="{W}"><w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote><w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote></w:footnotes>"#).into_bytes());
    members.insert(
        "word/_rels/footnotes.xml.rels".into(),
        format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL}"/>"#)
            .into_bytes(),
    );
    members.insert("docProps/app.xml".into(), br#"<?xml version="1.0" encoding="UTF-8"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><Application>Microsoft Word 12.0.0</Application></Properties>"#.to_vec());
    let timestamp = utc_timestamp(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs()),
    );
    members.insert("docProps/core.xml".into(), format!(r#"<?xml version="1.0" encoding="UTF-8"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title></dc:title><dc:creator></dc:creator><cp:keywords></cp:keywords><dcterms:created xsi:type="dcterms:W3CDTF">{timestamp}</dcterms:created><dcterms:modified xsi:type="dcterms:W3CDTF">{timestamp}</dcterms:modified></cp:coreProperties>"#).into_bytes());
    members.insert("docProps/custom.xml".into(), br#"<?xml version="1.0" encoding="UTF-8"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"/>"#.to_vec());
    if let Some(reference_doc) = reference_doc {
        let mut reference = Package::open(Cursor::new(reference_doc), PackageLimits::default())?;
        if !reference.contains("[Content_Types].xml") {
            return Err(Error::Unsupported(
                "reference document is not a DOCX package",
            ));
        }
        if !reference.contains("docProps/app.xml") {
            return Err(Error::Unsupported(
                "DOCX reference document has no docProps/app.xml",
            ));
        }
        for part in [
            "docProps/app.xml",
            "docProps/custom.xml",
            "word/styles.xml",
            "word/settings.xml",
            "word/webSettings.xml",
            "word/theme/theme1.xml",
            "word/fontTable.xml",
        ] {
            if reference.contains(part) {
                members.insert(part.to_owned(), reference.read(part)?);
            }
        }
    }
    write_deterministic(&members).map_err(Error::from)
}
