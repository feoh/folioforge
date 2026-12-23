//! EndNote XML bibliography reader.
//!
//! Each `record` element, wherever it is, becomes one CSL item in the
//! document's `references` metadata. Formatting inside fields is dropped.
use crate::bib::person_name;
use crate::csl::date::CslDate;
use crate::csl::{Reference, references_document, text_inlines, word_citation};
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::xml_tree::{self, Content, Element, MAX_XML_BYTES};
use folio_core::model::{Citation, CitationMode, Document, MetaValue, ValidationLimits};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;

const FORMAT: &str = "endnotexml";

pub struct EndNoteXmlReader;

impl Reader for EndNoteXmlReader {
    fn read(
        &self,
        source: &[u8],
        _: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        read_with_limits(source, context.validation_limits())
    }
}

/// Parse EndNote XML into Pandoc-compatible citation metadata.
pub fn read(source: &[u8]) -> Result<Document, FormatError> {
    read_with_limits(source, ValidationLimits::default())
}

fn read_with_limits(source: &[u8], limits: ValidationLimits) -> Result<Document, FormatError> {
    let error = |message: String| FormatError::new(FORMAT, message);
    if source.len() > MAX_XML_BYTES {
        return Err(error("input exceeds the 128 MiB limit".into()));
    }
    let source = std::str::from_utf8(source)
        .map_err(|cause| error(format!("input is not UTF-8: {cause}")))?
        .replace('\r', "");
    let content = xml_tree::parse(&source, limits).map_err(error)?;
    if !content
        .iter()
        .any(|item| matches!(item, Content::Element(_)))
    {
        return Err(error("XML document has no root element".into()));
    }
    let mut references = Vec::new();
    for item in &content {
        if let Content::Element(element) = item {
            collect_records(element, &mut references);
        }
    }
    Ok(references_document(references))
}

/// The citation in an EndNote field of a Word document and the items it
/// describes, or nothing if the field is not readable.
pub(crate) fn word_field_citation(source: &str) -> Option<(Vec<Citation>, Vec<Reference>)> {
    let content = xml_tree::parse(source, ValidationLimits::default()).ok()?;
    let root = content.iter().find_map(|item| match item {
        Content::Element(element) => Some(element),
        _ => None,
    })?;
    let mut citations = Vec::new();
    let mut references = Vec::new();
    for cite in root.named("Cite") {
        let text = |name: &str| cite.child(name).map(Element::text).unwrap_or_default();
        let mut id = String::new();
        if let Some(record) = cite.child("record") {
            let reference = reference(record);
            if let Some(MetaValue::String(own)) = reference.get("id") {
                id.clone_from(own);
            }
            references.push(reference);
        }
        citations.push(word_citation(
            id,
            &text("Prefix"),
            "",
            &text("Pages"),
            &text("Suffix"),
            CitationMode::NormalCitation,
        ));
    }
    Some((citations, references))
}

fn collect_records(element: &Element, references: &mut Vec<BTreeMap<String, MetaValue>>) {
    if element.name == "record" {
        references.push(reference(element));
        return;
    }
    for child in element.elements() {
        collect_records(child, references);
    }
}

/// Where a field occurs more than once, the last one counts.
fn reference(record: &Element) -> BTreeMap<String, MetaValue> {
    let mut variables = BTreeMap::new();
    let mut set = |name: &str, value: MetaValue| {
        variables.insert(name.to_owned(), value);
    };
    let kind = record
        .child("ref-type")
        .and_then(|element| element.attribute("name"));
    set(
        "type",
        MetaValue::String(csl_type(kind.unwrap_or_default()).to_owned()),
    );

    let foreign_key = record
        .named("foreign-keys")
        .flat_map(|keys| keys.named("key"))
        .last();
    let id = foreign_key.or_else(|| record.named("rec-number").last());
    set(
        "id",
        MetaValue::String(id.map(field_text).unwrap_or_default()),
    );

    let authors = record
        .named("contributors")
        .flat_map(|contributors| contributors.named("authors"))
        .flat_map(|authors| authors.named("author"))
        .map(|author| person_name(&field_text(author)))
        .collect::<Vec<_>>();
    if !authors.is_empty() {
        set("author", MetaValue::List(authors));
    }

    for title in record.named("titles").flat_map(Element::elements) {
        let variable = match title.name.as_str() {
            "title" => "title",
            "secondary-title" => "container-title",
            _ => continue,
        };
        set(variable, rich_text(title));
    }
    for field in record.elements() {
        let variable = match field.name.as_str() {
            "abstract" => "abstract",
            "isbn" => "isbn",
            "number" => "number",
            "orig-pub" => "original-publisher",
            "pages" => "pages",
            "pub-location" => "publisher-place",
            "publisher" => "publisher",
            "volume" => "volume",
            _ => continue,
        };
        set(variable, rich_text(field));
    }

    if record.child("dates").is_some() {
        let years = record
            .named("dates")
            .flat_map(|dates| dates.named("year"))
            .filter_map(|year| field_text(year).parse::<i64>().ok())
            .map(|year| vec![year])
            .collect();
        let date = CslDate {
            parts: years,
            ..CslDate::default()
        };
        set("issued", MetaValue::String(date.render()));
    }
    variables
}

fn field_text(element: &Element) -> String {
    element.text().trim().to_owned()
}

fn rich_text(element: &Element) -> MetaValue {
    MetaValue::Inlines(text_inlines(&field_text(element)))
}

fn csl_type(name: &str) -> &'static str {
    match name {
        "Aggregated Database" | "Dataset" | "Online Database" => "dataset",
        "Ancient Text" | "Classical Work" => "classic",
        "Artwork" | "Audiovisual Material" | "Chart or Table" | "Figure" => "graphic",
        "Bill" | "Statute" => "legislation",
        "Blog" => "post-weblog",
        "Book" | "Dictionary" | "Edited Book" | "Electronic Book" | "Encyclopedia" => "book",
        "Book Section" | "Electronic Book Section" => "chapter",
        "Case" => "legal_case",
        "Conference Paper" | "Electronic Article" => "article",
        "Conference Proceedings" | "Serial" => "periodical",
        "Film or Broadcast" => "motion_picture",
        "Hearing" => "hearing",
        "Interview" => "interview",
        "Journal Article" => "article-journal",
        "Legal Rule or Regulation" => "regulation",
        "Magazine Article" => "article-magazine",
        "Manuscript" => "manuscript",
        "Map" => "map",
        "Music" => "musical_score",
        "Newspaper Article" => "article-newspaper",
        "Online Multimedia" | "Web Page" => "webpage",
        "Pamphlet" => "pamphlet",
        "Patent" => "patent",
        "Personal Communication" => "personal_communication",
        "Press Release" | "Report" => "report",
        "Standard" => "standard",
        "Thesis" => "thesis",
        "Unpublished Work" => "unpublished",
        _ => "document",
    }
}
