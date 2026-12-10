//! Bounded Document-to-DOCX output using the shared OPC and Word part helpers.
use crate::{
    office_package::allocate_relationship_id,
    package::{PackageError, write_deterministic},
    registry::{ArtifactSink, FormatError, FormatOptions, OutputKind, Writer},
};
use folio_core::{
    model::{Attr, Block, Document, Inline},
    resource::ConversionContext,
};
use std::collections::{BTreeMap, BTreeSet};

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
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let bytes = encode(document).map_err(|e| FormatError::new("docx", e.to_string()))?;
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

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn inlines(input: &[Inline], out: &mut String) -> Result<(), Error> {
    inline_runs(input, out, "")
}

fn inline_runs(input: &[Inline], out: &mut String, properties: &str) -> Result<(), Error> {
    for item in input {
        match item {
            Inline::Str(s) => out.push_str(&format!("<w:r>{properties}<w:t xml:space=\"preserve\">{}</w:t></w:r>", esc(s))),
            Inline::Space => out.push_str(&format!("<w:r>{properties}<w:t xml:space=\"preserve\"> </w:t></w:r>")),
            Inline::SoftBreak => out.push_str("<w:r><w:br/></w:r>"),
            Inline::LineBreak => out.push_str("<w:r><w:br w:type=\"textWrapping\"/></w:r>"),
            Inline::Emph(xs) | Inline::Strong(xs) | Inline::Strikeout(xs) | Inline::Underline(xs) => {
                let property = match item { Inline::Emph(_) => "<w:i/>", Inline::Strong(_) => "<w:b/>", Inline::Strikeout(_) => "<w:strike/>", _ => "<w:u w:val=\"single\"/>" };
                let current = properties.replace("</w:rPr>", "");
                let combined = format!("<w:rPr>{current}{property}</w:rPr>");
                inline_runs(xs, out, &combined)?;
            }
            Inline::Code(_, s) => out.push_str(&format!("<w:r><w:rPr><w:rStyle w:val=\"VerbatimChar\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>", esc(s))),
            Inline::Superscript(xs) | Inline::Subscript(xs) => {
                let pos = if matches!(item, Inline::Superscript(_)) { "superscript" } else { "subscript" };
                let current = properties.replace("</w:rPr>", "");
                let combined = format!("<w:rPr>{current}<w:vertAlign w:val=\"{pos}\"/></w:rPr>");
                inline_runs(xs, out, &combined)?;
            }
            Inline::Span(attr, xs) if attr_is_empty(attr) => inline_runs(xs, out, properties)?,
            Inline::Span(..) => return Err(Error::Unsupported("attributed span")),
            Inline::Quoted(_, xs) => inline_runs(xs, out, properties)?,
            Inline::Link(..) => return Err(Error::Unsupported("link targets (relationships not yet supported)")),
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

fn paragraph(xs: &[Inline], out: &mut String, style: Option<&str>) -> Result<(), Error> {
    out.push_str("<w:p>");
    if let Some(style) = style {
        out.push_str(&format!(
            "<w:pPr><w:pStyle w:val=\"{}\"/></w:pPr>",
            esc(style)
        ));
    }
    inlines(xs, out)?;
    out.push_str("</w:p>");
    Ok(())
}
fn blocks(
    items: &[Block],
    out: &mut String,
    next_num: &mut u32,
    numbering: &mut String,
) -> Result<(), Error> {
    for block in items {
        match block {
            Block::Plain(xs) | Block::Para(xs) => paragraph(xs, out, None)?,
            Block::Header(level, attr, xs) if (1..=6).contains(level) && attr_is_empty(attr) => paragraph(xs, out, Some(&format!("Heading{level}")))?,
            Block::Header(level, _, _) if !(1..=6).contains(level) => return Err(Error::Unsupported("heading level outside 1..=6")),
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
            Block::BlockQuote(xs) => { out.push_str("<w:p><w:pPr><w:pStyle w:val=\"Quote\"/></w:pPr></w:p>"); blocks(xs, out, next_num, numbering)?; }
            Block::Div(_, xs) => blocks(xs, out, next_num, numbering)?,
            Block::Table(_) => return Err(Error::Unsupported("Table (writer table mapping not yet supported)")),
            Block::LineBlock(_) | Block::CodeBlock(..) | Block::RawBlock(..) | Block::DefinitionList(..) | Block::Figure(..) => return Err(Error::Unsupported("block constructor")),
        }
    }
    Ok(())
}

pub(super) fn encode(document: &Document) -> Result<Vec<u8>, Error> {
    if !document.metadata.is_empty() {
        return Err(Error::Unsupported("document metadata"));
    }
    if !document.media_references.is_empty() || !document.media.is_empty() {
        return Err(Error::Unsupported("document media"));
    }
    let mut body = String::new();
    let mut numbering = String::new();
    let mut next_num = 1;
    blocks(&document.blocks, &mut body, &mut next_num, &mut numbering)?;
    let mut members = BTreeMap::new();
    let root_relationship_id = allocate_relationship_id(&BTreeSet::new());
    let mut document_relationship_ids = BTreeSet::new();
    let styles_relationship_id = allocate_relationship_id(&document_relationship_ids);
    document_relationship_ids.insert(styles_relationship_id.clone());
    let numbering_relationship_id = allocate_relationship_id(&document_relationship_ids);
    members.insert("[Content_Types].xml".into(), format!(r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="{CT}"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="odttf" ContentType="application/vnd.openxmlformats-officedocument.obfuscatedFont"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/></Types>"#).into_bytes());
    members.insert("_rels/.rels".into(), format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL}"><Relationship Id="{root_relationship_id}" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#).into_bytes());
    members.insert("word/_rels/document.xml.rels".into(), format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL}"><Relationship Id="{styles_relationship_id}" Type="{R}/styles" Target="styles.xml"/><Relationship Id="{numbering_relationship_id}" Type="{R}/numbering" Target="numbering.xml"/></Relationships>"#).into_bytes());
    members.insert("word/document.xml".into(), format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>{body}<w:sectPr/></w:body></w:document>"#).into_bytes());
    members.insert("word/styles.xml".into(), format!(r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Quote"><w:basedOn w:val="Normal"/><w:name w:val="Quote"/></w:style><w:style w:type="character" w:styleId="VerbatimChar"><w:name w:val="Verbatim Char"/></w:style>{}</w:styles>"#, (1..=6).map(|n| format!("<w:style w:type=\"paragraph\" w:styleId=\"Heading{n}\"><w:basedOn w:val=\"Normal\"/><w:name w:val=\"heading {n}\"/></w:style>")).collect::<String>()).into_bytes());
    members.insert(
        "word/numbering.xml".into(),
        format!(r#"<w:numbering xmlns:w="{W}">{numbering}</w:numbering>"#).into_bytes(),
    );
    write_deterministic(&members).map_err(Error::from)
}
