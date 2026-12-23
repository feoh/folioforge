//! Book metadata and its form in the package document.

use super::xml::{Node, element, text_element};
use crate::{
    xml_doc::text_of,
    xml_tree::{Content, Element},
};
use folio_core::model::{Document, MetaValue, ValidationLimits};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Version {
    Epub2,
    Epub3,
}

impl Version {
    /// The attribute that names what a `meta` element is about.
    fn property_attribute(self) -> &'static str {
        match self {
            Self::Epub2 => "name",
            Self::Epub3 => "property",
        }
    }
}

/// Fields with plain text, in the order they are written.
const PLAIN_FIELDS: [&str; 7] = [
    "description",
    "type",
    "format",
    "publisher",
    "source",
    "relation",
    "coverage",
];

#[derive(Default)]
struct Refined {
    text: String,
    file_as: Option<String>,
    /// Title type, creator role, identifier scheme or date event.
    kind: Option<String>,
}

#[derive(Default)]
struct Subject {
    text: String,
    authority: Option<String>,
    term: Option<String>,
}

#[derive(Default)]
pub(super) struct Metadata {
    identifiers: Vec<Refined>,
    titles: Vec<Refined>,
    dates: Vec<Refined>,
    pub language: String,
    creators: Vec<Refined>,
    contributors: Vec<Refined>,
    subjects: Vec<Subject>,
    /// Fields among [`PLAIN_FIELDS`], in that order.
    plain: Vec<(&'static str, String)>,
    rights: Option<String>,
    collection: Option<String>,
    group_position: Option<String>,
    pub cover_image: Option<String>,
    pub stylesheets: Vec<String>,
    pub page_direction: Option<&'static str>,
    ibooks: Vec<(String, String)>,
    calibre: Vec<(String, String)>,
    access_modes: Vec<String>,
    access_modes_sufficient: Vec<String>,
    accessibility_features: Vec<String>,
    accessibility_hazards: Vec<String>,
    accessibility_summary: Option<String>,
}

/// The text of a metadata value, without its markup.
pub(super) fn plain_text(value: &MetaValue) -> String {
    match value {
        MetaValue::String(text) => text.clone(),
        MetaValue::Bool(value) => value.to_string(),
        MetaValue::Inlines(inlines) => text_of(inlines),
        MetaValue::Blocks(_) => crate::html::page::plain_text(value),
        MetaValue::List(_) | MetaValue::Map(_) => String::new(),
    }
}

pub(super) fn values(value: Option<&MetaValue>) -> Vec<&MetaValue> {
    match value {
        None => Vec::new(),
        Some(MetaValue::List(values)) => values.iter().collect(),
        Some(value) => vec![value],
    }
}

impl Metadata {
    pub(super) fn from_document(document: &Document) -> Self {
        let field = |name: &str| document.metadata.get(name);
        let text = |name: &str| field(name).map(plain_text);
        let texts = |name: &str| {
            values(field(name))
                .into_iter()
                .map(plain_text)
                .collect::<Vec<_>>()
        };
        let refined = |name: &str, kind: &str| {
            values(field(name))
                .into_iter()
                .map(|value| Refined::new(value, kind))
                .collect::<Vec<_>>()
        };
        let pairs = |name: &str| match field(name) {
            Some(MetaValue::Map(values)) => values
                .iter()
                .map(|(name, value)| (name.clone(), plain_text(value)))
                .collect(),
            _ => Vec::new(),
        };
        let defaults = |name: &str, defaults: &[&str]| match field(name) {
            Some(_) => texts(name),
            None => defaults.iter().map(|value| (*value).to_owned()).collect(),
        };
        let mut dates = refined("date", "event");
        dates.retain_mut(|date| match normalize_date(&date.text) {
            Some(text) => {
                date.text = text;
                true
            }
            None => false,
        });
        let mut creators = refined("creator", "role");
        if creators.is_empty() {
            creators.extend(
                values(field("author"))
                    .into_iter()
                    .filter(|author| !matches!(author, MetaValue::Bool(_)))
                    .filter(|value| !matches!(value, MetaValue::Map(_) | MetaValue::List(_)))
                    .map(|value| Refined {
                        text: plain_text(value),
                        kind: Some("author".into()),
                        file_as: None,
                    }),
            );
        }
        Self {
            identifiers: refined("identifier", "scheme"),
            titles: refined("title", "type"),
            dates,
            language: text("language")
                .or_else(|| text("lang"))
                .unwrap_or_default(),
            creators,
            contributors: refined("contributor", "role"),
            subjects: values(field("subject"))
                .into_iter()
                .map(Subject::new)
                .collect(),
            plain: PLAIN_FIELDS
                .iter()
                .filter_map(|name| Some((*name, text(name)?)))
                .collect(),
            rights: text("rights"),
            collection: text("belongs-to-collection"),
            group_position: text("group-position"),
            cover_image: text("cover-image"),
            stylesheets: values(field("css").or_else(|| field("stylesheet")))
                .into_iter()
                .map(plain_text)
                .collect(),
            page_direction: match text("page-progression-direction")
                .unwrap_or_default()
                .to_lowercase()
                .as_str()
            {
                "ltr" => Some("ltr"),
                "rtl" => Some("rtl"),
                _ => None,
            },
            ibooks: pairs("ibooks"),
            calibre: pairs("calibre"),
            access_modes: defaults("accessModes", &["textual"]),
            access_modes_sufficient: defaults("accessModeSufficient", &["textual"]),
            accessibility_features: defaults(
                "accessibilityFeatures",
                &[
                    "alternativeText",
                    "readingOrder",
                    "structuralNavigation",
                    "tableOfContents",
                ],
            ),
            accessibility_hazards: defaults("accessibilityHazards", &["none"]),
            accessibility_summary: text("accessibilitySummary"),
        }
    }

    /// Add Dublin Core elements. They come before what the document says, and
    /// replace it where a book has a field only once.
    pub(super) fn merge_elements(
        &mut self,
        source: &str,
        limits: ValidationLimits,
    ) -> Result<(), String> {
        let content = crate::xml_tree::parse(source, limits)?;
        let elements = content
            .iter()
            .filter_map(|content| match content {
                Content::Element(element) => Some(element),
                Content::Text(_) => None,
            })
            .collect::<Vec<_>>();
        // A property of an element, given as an attribute or by a `meta`.
        let property = |element: &Element, name: &str| {
            element.attribute(name).map(str::to_owned).or_else(|| {
                let id = format!("#{}", element.attribute("id")?);
                elements
                    .iter()
                    .find(|other| {
                        other.name == "meta"
                            && other.attribute("refines") == Some(&id)
                            && other.attribute("property") == Some(name)
                    })
                    .map(|other| other.text())
            })
        };
        let refined = |element: &Element, kind: &str| Refined {
            text: element.text(),
            file_as: property(element, "file-as"),
            kind: property(element, kind),
        };
        let mut added = Self::default();
        for element in &elements {
            if element.prefix != "dc" {
                continue;
            }
            match element.name.as_str() {
                "identifier" => added.identifiers.push(refined(element, "scheme")),
                "title" => added.titles.push(Refined {
                    kind: property(element, "type").or_else(|| property(element, "title-type")),
                    ..refined(element, "type")
                }),
                "date" => {
                    let mut date = refined(element, "event");
                    if let Some(text) = normalize_date(&date.text) {
                        date.text = text;
                        added.dates.push(date);
                    }
                }
                "language" => added.language = element.text(),
                "creator" => added.creators.push(refined(element, "role")),
                "contributor" => added.contributors.push(refined(element, "role")),
                "subject" => added.subjects.push(Subject {
                    text: element.text(),
                    authority: property(element, "authority"),
                    term: property(element, "term"),
                }),
                "rights" => added.rights = Some(element.text()),
                name => {
                    if let Some(name) = PLAIN_FIELDS.iter().find(|known| **known == name) {
                        added.plain.push((*name, element.text()));
                    }
                }
            }
        }
        for (own, added) in [
            (&mut self.identifiers, added.identifiers),
            (&mut self.titles, added.titles),
            (&mut self.dates, added.dates),
            (&mut self.creators, added.creators),
            (&mut self.contributors, added.contributors),
        ] {
            own.splice(0..0, added);
        }
        self.subjects.splice(0..0, added.subjects);
        if !added.language.is_empty() {
            self.language = added.language;
        }
        if added.rights.is_some() {
            self.rights = added.rights;
        }
        self.plain = PLAIN_FIELDS
            .iter()
            .filter_map(|name| {
                let named = |(field, _): &&(&str, String)| field == name;
                added
                    .plain
                    .iter()
                    .rev()
                    .find(named)
                    .or_else(|| self.plain.iter().find(named))
                    .cloned()
            })
            .collect();
        Ok(())
    }

    /// Fill in what a book must have.
    pub(super) fn complete(&mut self, identifier: String, language: String, timestamp: &str) {
        if self.identifiers.is_empty() {
            self.identifiers.push(Refined {
                text: identifier,
                ..Refined::default()
            });
        }
        if self.language.is_empty() {
            self.language = language;
        }
        if self.dates.is_empty() {
            self.dates.push(Refined {
                text: timestamp.to_owned(),
                ..Refined::default()
            });
        }
    }

    pub(super) fn has_identifier(&self) -> bool {
        !self.identifiers.is_empty()
    }

    pub(super) fn identifier(&self) -> &str {
        self.identifiers
            .first()
            .map_or("", |identifier| &identifier.text)
    }

    /// The first title without markup.
    pub(super) fn title(&self) -> Option<&str> {
        self.titles.first().map(|title| title.text.as_str())
    }

    pub(super) fn element(
        &self,
        version: Version,
        timestamp: &str,
        cover_id: Option<&str>,
    ) -> Node {
        let mut nodes = Vec::new();
        for (id, identifier) in with_ids("epub-id", &self.identifiers) {
            identifier.identifier_nodes(version, &id, &mut nodes);
        }
        for (id, title) in with_ids("epub-title", &self.titles) {
            title.title_nodes(version, &id, &mut nodes);
        }
        if version == Version::Epub3 {
            if let Some(date) = self.dates.first() {
                nodes.push(text_element("dc:date", &[("id", "epub-date")], &date.text));
            }
        } else {
            for (id, date) in with_ids("epub-date", &self.dates) {
                nodes.push(refined_element(
                    "dc:date",
                    &[("id", Some(&id)), ("opf:event", date.kind.as_deref())],
                    &date.text,
                ));
            }
        }
        nodes.push(text_element("dc:language", &[], &self.language));
        let label = version.property_attribute();
        for (name, value) in &self.ibooks {
            nodes.push(text_element(
                "meta",
                &[(label, &format!("ibooks:{name}"))],
                value,
            ));
        }
        for (name, value) in &self.calibre {
            nodes.push(element(
                "meta",
                &[(label, &format!("calibre:{name}")), ("content", value)],
                Vec::new(),
            ));
        }
        for (name, base, people) in [
            ("dc:creator", "epub-creator", &self.creators),
            ("dc:contributor", "epub-contributor", &self.contributors),
        ] {
            for (id, person) in with_ids(base, people) {
                person.person_nodes(version, name, &id, &mut nodes);
            }
        }
        for (id, subject) in with_ids("subject", &self.subjects) {
            subject.nodes(version, &id, &mut nodes);
        }
        for (name, text) in &self.plain {
            let name = match *name {
                "description" => "dc:description",
                "type" => "dc:type",
                "format" => "dc:format",
                "publisher" => "dc:publisher",
                "source" => "dc:source",
                "relation" => "dc:relation",
                _ => "dc:coverage",
            };
            nodes.push(text_element(name, &[], text));
        }
        if let Some(rights) = &self.rights {
            nodes.push(text_element("dc:rights", &[], rights));
        }
        if let Some(cover_id) = cover_id {
            nodes.push(element(
                "meta",
                &[("name", "cover"), ("content", cover_id)],
                Vec::new(),
            ));
        }
        if version == Version::Epub3 {
            nodes.push(property("dcterms:modified", timestamp));
        }
        self.collection_nodes(label, &mut nodes);
        if version == Version::Epub3 {
            self.accessibility_nodes(&mut nodes);
        }
        element(
            "metadata",
            &[
                ("xmlns:dc", "http://purl.org/dc/elements/1.1/"),
                ("xmlns:opf", "http://www.idpf.org/2007/opf"),
            ],
            nodes,
        )
    }

    fn collection_nodes(&self, label: &'static str, nodes: &mut Vec<Node>) {
        const ID: &str = "epub-collection-1";
        let Some(collection) = &self.collection else {
            return;
        };
        nodes.push(text_element(
            "meta",
            &[(label, "belongs-to-collection"), ("id", ID)],
            collection,
        ));
        let refines = format!("#{ID}");
        let mut refine = |name: &str, value: &str| {
            nodes.push(text_element(
                "meta",
                &[("refines", &refines), (label, name)],
                value,
            ));
        };
        refine("collection-type", "series");
        if let Some(position) = &self.group_position {
            refine("group-position", position);
        }
    }

    fn accessibility_nodes(&self, nodes: &mut Vec<Node>) {
        for (name, values) in [
            ("schema:accessMode", &self.access_modes),
            ("schema:accessModeSufficient", &self.access_modes_sufficient),
            ("schema:accessibilityFeature", &self.accessibility_features),
            ("schema:accessibilityHazard", &self.accessibility_hazards),
        ] {
            nodes.extend(values.iter().map(|value| property(name, value)));
        }
        if let Some(summary) = &self.accessibility_summary {
            nodes.push(property("schema:accessibilitySummary", summary));
        }
    }
}

fn with_ids<'a, T>(base: &'a str, items: &'a [T]) -> impl Iterator<Item = (String, &'a T)> {
    items
        .iter()
        .enumerate()
        .map(move |(index, item)| (format!("{base}-{}", index + 1), item))
}

fn property(name: &str, value: &str) -> Node {
    text_element("meta", &[("property", name)], value)
}

fn refinement(id: &str, name: &str, value: &str) -> Node {
    text_element(
        "meta",
        &[("refines", &format!("#{id}")), ("property", name)],
        value,
    )
}

fn refined_element(
    name: &'static str,
    attributes: &[(&'static str, Option<&str>)],
    text: &str,
) -> Node {
    let attributes = attributes
        .iter()
        .filter_map(|(name, value)| Some((*name, (*value)?)))
        .collect::<Vec<_>>();
    text_element(name, &attributes, text)
}

impl Refined {
    fn new(value: &MetaValue, kind: &str) -> Self {
        match value {
            MetaValue::Map(fields) => Self {
                text: fields.get("text").map(plain_text).unwrap_or_default(),
                file_as: fields.get("file-as").map(plain_text),
                kind: fields.get(kind).map(plain_text),
            },
            value => Self {
                text: plain_text(value),
                ..Self::default()
            },
        }
    }

    fn identifier_nodes(&self, version: Version, id: &str, nodes: &mut Vec<Node>) {
        if version == Version::Epub2 {
            nodes.push(refined_element(
                "dc:identifier",
                &[("id", Some(id)), ("opf:scheme", self.kind.as_deref())],
                &self.text,
            ));
            return;
        }
        nodes.push(text_element("dc:identifier", &[("id", id)], &self.text));
        if let Some(scheme) = &self.kind {
            nodes.push(text_element(
                "meta",
                &[
                    ("refines", &format!("#{id}")),
                    ("property", "identifier-type"),
                    ("scheme", "onix:codelist5"),
                ],
                onix_code(scheme),
            ));
        }
    }

    fn title_nodes(&self, version: Version, id: &str, nodes: &mut Vec<Node>) {
        if version == Version::Epub2 {
            nodes.push(refined_element(
                "dc:title",
                &[("id", Some(id)), ("opf:file-as", self.file_as.as_deref())],
                &self.text,
            ));
            return;
        }
        nodes.push(text_element("dc:title", &[("id", id)], &self.text));
        if let Some(file_as) = &self.file_as {
            nodes.push(refinement(id, "file-as", file_as));
        }
        if let Some(kind) = &self.kind {
            nodes.push(refinement(id, "title-type", kind));
        }
    }

    fn person_nodes(&self, version: Version, name: &'static str, id: &str, nodes: &mut Vec<Node>) {
        let role = self.kind.as_deref().and_then(super::relators::code);
        if version == Version::Epub2 {
            nodes.push(refined_element(
                name,
                &[
                    ("id", Some(id)),
                    ("opf:file-as", self.file_as.as_deref()),
                    ("opf:role", role),
                ],
                &self.text,
            ));
            return;
        }
        nodes.push(text_element(name, &[("id", id)], &self.text));
        if let Some(file_as) = &self.file_as {
            nodes.push(refinement(id, "file-as", file_as));
        }
        if let Some(role) = role {
            nodes.push(text_element(
                "meta",
                &[
                    ("refines", &format!("#{id}")),
                    ("property", "role"),
                    ("scheme", "marc:relators"),
                ],
                role,
            ));
        }
    }
}

impl Subject {
    fn new(value: &MetaValue) -> Self {
        match value {
            MetaValue::Map(fields) => Self {
                text: fields.get("text").map(plain_text).unwrap_or_default(),
                authority: fields.get("authority").map(plain_text),
                term: fields.get("term").map(plain_text),
            },
            value => Self {
                text: plain_text(value),
                ..Self::default()
            },
        }
    }

    fn nodes(&self, version: Version, id: &str, nodes: &mut Vec<Node>) {
        nodes.push(text_element("dc:subject", &[("id", id)], &self.text));
        if version == Version::Epub2 {
            return;
        }
        if let Some(authority) = &self.authority {
            nodes.push(refinement(id, "authority", authority));
            if let Some(term) = &self.term {
                nodes.push(refinement(id, "term", term));
            }
        }
    }
}

/// Code of an identifier scheme in ONIX code list 5.
fn onix_code(scheme: &str) -> &'static str {
    match scheme {
        "ISBN-10" => "02",
        "GTIN-13" => "03",
        "UPC" => "04",
        "ISMN-10" => "05",
        "DOI" => "06",
        "LCCN" => "13",
        "GTIN-14" => "14",
        "ISBN-13" => "15",
        "Legal deposit number" => "17",
        "URN" => "22",
        "OCLC" => "23",
        "ISMN-13" => "25",
        "ISBN-A" => "26",
        "JP" => "27",
        "OLCC" => "28",
        _ => "01",
    }
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// A date in one of the usual forms as `YYYY-MM-DD`. A year alone, or with a
/// month, stays as it is.
pub(crate) fn normalize_date(text: &str) -> Option<String> {
    let text = text.trim();
    if text.len() == 4 && text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Some(text.to_owned());
    }
    if let Some((year, month)) = text.split_once('-')
        && number(year, 4..=4).is_some()
        && number(month, 2..=2).is_some_and(|month| (1..=12).contains(&month))
    {
        return Some(text.to_owned());
    }
    let (year, month, day) = numeric_date(text).or_else(|| named_date(text))?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    (1..=days)
        .contains(&day)
        .then(|| format!("{year:04}-{month:02}-{day:02}"))
}

fn number(text: &str, digits: std::ops::RangeInclusive<usize>) -> Option<u32> {
    (digits.contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

fn numeric_date(text: &str) -> Option<(u32, u32, u32)> {
    let parts = text.split('-').collect::<Vec<_>>();
    if let [year, month, day] = parts.as_slice() {
        return Some((
            number(year, 4..=4)?,
            number(month, 2..=2)?,
            number(day, 2..=2)?,
        ));
    }
    let parts = text.split('/').collect::<Vec<_>>();
    if let [month, day, year] = parts.as_slice() {
        return Some((
            number(year, 4..=4)?,
            number(month, 2..=2)?,
            number(day, 2..=2)?,
        ));
    }
    match text.len() {
        8 => {
            number(text, 8..=8)?;
            Some((
                number(&text[..4], 4..=4)?,
                number(&text[4..6], 2..=2)?,
                number(&text[6..], 2..=2)?,
            ))
        }
        6 => {
            number(text, 6..=6)?;
            Some((number(&text[..4], 4..=4)?, number(&text[4..], 2..=2)?, 1))
        }
        _ => None,
    }
}

/// `3 May 2021`, `May 3, 2021` or `Sep. 3, 2021`.
fn named_date(text: &str) -> Option<(u32, u32, u32)> {
    let words = text.split_whitespace().collect::<Vec<_>>();
    let [first, second, year] = words.as_slice() else {
        return None;
    };
    let month = |matches: &dyn Fn(&str) -> bool| {
        MONTHS
            .iter()
            .position(|month| matches(month))
            .and_then(|index| u32::try_from(index + 1).ok())
    };
    let year = number(year, 4..=4)?;
    let name = second.to_lowercase();
    if let Some(month) = month(&|month| month == name || month[..3] == name) {
        return Some((year, month, number(first, 1..=2)?));
    }
    let name = first.to_lowercase();
    let month = month(&|month| month == name || name.strip_suffix('.') == Some(&month[..3]))?;
    Some((year, month, number(second.strip_suffix(',')?, 1..=2)?))
}

#[cfg(test)]
mod tests {
    use super::normalize_date;

    #[test]
    fn usual_dates_are_normalized() {
        for (date, expected) in [
            ("2020-03-04", Some("2020-03-04")),
            ("3 May 2021", Some("2021-05-03")),
            ("May 3, 2021", Some("2021-05-03")),
            ("2021", Some("2021")),
            ("2021-02-30", None),
            ("May 2021", None),
            ("Sep. 3, 2021", Some("2021-09-03")),
            ("Sep 3, 2021", None),
            ("2021-05", Some("2021-05")),
            ("1/2/2020", None),
            ("é2-3é", None),
        ] {
            assert_eq!(normalize_date(date).as_deref(), expected, "{date}");
        }
    }
}
