//! The parts around the text: styles, settings, properties and relationships.
use super::DocumentWriter;
use crate::{
    docx::{
        reader::{relationships_part, resolve_target},
        xml::{self, escape},
    },
    highlight::{BUILT_IN_STYLES, looks::Palette},
    html::terms,
    layout::Doc,
    opendocument::HIGHLIGHT_TOKENS,
    package::{
        NodeBudget, Package, PackageError, PackageLimits, ReferenceError, write_deterministic,
    },
    registry::{FormatError, SyntaxHighlighting},
    template::{self, FragmentWriter, TemplateContext},
};
use folio_core::{
    model::{Block, DiagnosticCode, Inline, MetaValue},
    resource::ConversionContext,
};
use quick_xml::events::Event;
use std::{
    collections::{BTreeMap, HashMap},
    io::Cursor,
    time::{SystemTime, UNIX_EPOCH},
};

const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str = "word/document.xml";
const MAIN_RELATIONSHIPS: &str = "word/_rels/document.xml.rels";
/// Page setup where the reference document has none.
const DEFAULT_SECTION: &str =
    "<w:sectPr><w:footnotePr><w:numRestart w:val=\"eachSect\"/></w:footnotePr></w:sectPr>";
const DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
/// Namespaces declared on every part that holds text.
const TEXT_NAMESPACES: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:w10=\"urn:schemas-microsoft-com:office:word\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"";

const DEFAULT_PARTS: [(&str, &str); 11] = [
    ("docProps/app.xml", include_str!("../reference/app.xml")),
    (
        "word/_rels/document.xml.rels",
        include_str!("../reference/document.rels.xml"),
    ),
    (
        "word/comments.xml",
        include_str!("../reference/comments.xml"),
    ),
    (
        "word/document.xml",
        include_str!("../reference/document.xml"),
    ),
    (
        "word/fontTable.xml",
        include_str!("../reference/fontTable.xml"),
    ),
    (
        "word/footnotes.xml",
        include_str!("../reference/footnotes.xml"),
    ),
    (
        "word/numbering.xml",
        include_str!("../reference/numbering.xml"),
    ),
    (
        "word/settings.xml",
        include_str!("../reference/settings.xml"),
    ),
    ("word/styles.xml", include_str!("../reference/styles.xml")),
    (
        "word/theme/theme1.xml",
        include_str!("../reference/theme1.xml"),
    ),
    (
        "word/webSettings.xml",
        include_str!("../reference/webSettings.xml"),
    ),
];

/// What the default reference document has besides, to be a package of its own.
const PACKAGE_PARTS: [(&str, &str); 5] = [
    (
        "[Content_Types].xml",
        include_str!("../reference/content-types.xml"),
    ),
    ("_rels/.rels", include_str!("../reference/package.rels.xml")),
    ("docProps/core.xml", include_str!("../reference/core.xml")),
    (
        "docProps/custom.xml",
        include_str!("../reference/custom.xml"),
    ),
    (
        "word/_rels/footnotes.xml.rels",
        include_str!("../reference/footnotes.rels.xml"),
    ),
];

/// All parts of the default reference document.
pub(crate) fn reference_parts() -> impl Iterator<Item = (&'static str, &'static str)> {
    PACKAGE_PARTS.into_iter().chain(DEFAULT_PARTS)
}

/// Settings every document starts from; a reference document's own win.
const DEFAULT_SETTINGS: [(&str, &str); 17] = [
    ("zoom", "<w:zoom w:percent=\"100\" />"),
    ("embedSystemFonts", "<w:embedSystemFonts />"),
    (
        "proofState",
        "<w:proofState w:spelling=\"clean\" w:grammar=\"clean\" />",
    ),
    (
        "stylePaneFormatFilter",
        "<w:stylePaneFormatFilter w:val=\"0004\" />",
    ),
    ("doNotTrackMoves", "<w:doNotTrackMoves />"),
    ("defaultTabStop", "<w:defaultTabStop w:val=\"720\" />"),
    (
        "drawingGridHorizontalSpacing",
        "<w:drawingGridHorizontalSpacing w:val=\"360\" />",
    ),
    (
        "drawingGridVerticalSpacing",
        "<w:drawingGridVerticalSpacing w:val=\"360\" />",
    ),
    (
        "displayHorizontalDrawingGridEvery",
        "<w:displayHorizontalDrawingGridEvery w:val=\"0\" />",
    ),
    (
        "displayVerticalDrawingGridEvery",
        "<w:displayVerticalDrawingGridEvery w:val=\"0\" />",
    ),
    (
        "characterSpacingControl",
        "<w:characterSpacingControl w:val=\"doNotCompress\" />",
    ),
    ("savePreviewPicture", "<w:savePreviewPicture />"),
    ("rsids", "<w:rsids>\n  </w:rsids>"),
    ("themeFontLang", "<w:themeFontLang w:val=\"en-US\" />"),
    (
        "clrSchemeMapping",
        "<w:clrSchemeMapping w:bg1=\"light1\" w:t1=\"dark1\" w:bg2=\"light2\" w:t2=\"dark2\" w:accent1=\"accent1\" w:accent2=\"accent2\" w:accent3=\"accent3\" w:accent4=\"accent4\" w:accent5=\"accent5\" w:accent6=\"accent6\" w:hyperlink=\"hyperlink\" w:followedHyperlink=\"followedHyperlink\" />",
    ),
    ("decimalSymbol", "<w:decimalSymbol w:val=\".\" />"),
    ("listSeparator", "<w:listSeparator w:val=\",\" />"),
];

/// Order the schema prescribes for settings. Notes settings are left out, as
/// they name separator notes that the writer numbers itself.
const SETTINGS_ORDER: &str = "writeProtection view zoom removePersonalInformation removeDateAndTime doNotDisplayPageBoundaries displayBackgroundShape printPostScriptOverText printFractionalCharacterWidth printFormsData embedTrueTypeFonts embedSystemFonts saveSubsetFonts saveFormsData mirrorMargins alignBordersAndEdges bordersDoNotSurroundHeader bordersDoNotSurroundFooter gutterAtTop hideSpellingErrors hideGrammaticalErrors activeWritingStyle proofState formsDesign attachedTemplate linkStyles stylePaneFormatFilter stylePaneSortMethod documentType mailMerge revisionView trackRevisions doNotTrackMoves doNotTrackFormatting documentProtection autoFormatOverride styleLockTheme styleLockQFSet defaultTabStop autoHyphenation consecutiveHyphenLimit hyphenationZone doNotHyphenateCaps showEnvelope summaryLength clickAndTypeStyle defaultTableStyle evenAndOddHeaders bookFoldRevPrinting bookFoldPrinting bookFoldPrintingSheets drawingGridHorizontalSpacing drawingGridVerticalSpacing displayHorizontalDrawingGridEvery displayVerticalDrawingGridEvery doNotUseMarginsForDrawingGridOrigin drawingGridHorizontalOrigin drawingGridVerticalOrigin doNotShadeFormData noPunctuationKerning characterSpacingControl printTwoOnOne strictFirstAndLastChars noLineBreaksAfter noLineBreaksBefore savePreviewPicture doNotValidateAgainstSchema saveInvalidXml ignoreMixedContent alwaysShowPlaceholderText doNotDemarcateInvalidXml saveXmlDataOnly useXSLTWhenSaving saveThroughXslt showXMLTags alwaysMergeEmptyNamespace updateFields hdrShapeDefaults compat docVars rsids attachedSchema themeFontLang clrSchemeMapping doNotIncludeSubdocsInStats doNotAutoCompressPictures forceUpgrade captions readModeInkLockDown smartTagType schemaLibrary shapeDefaults doNotEmbedSmartTags decimalSymbol listSeparator";

/// A direct child of a part's root element, as written there.
pub(crate) struct Fragment {
    /// Local name.
    pub(crate) name: String,
    attributes: Vec<(String, String)>,
    pub(crate) source: String,
}

impl Fragment {
    pub(crate) fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find_map(|(key, value)| (key == name).then_some(value.as_str()))
    }
}

/// The start tag of the root element at `depth` zero, and what the element at
/// the given path directly contains.
pub(crate) fn fragments(source: &str, path: &[&str]) -> Result<(String, Vec<Fragment>), String> {
    let mut reader = quick_xml::Reader::from_str(source);
    let mut root = String::new();
    let mut found = Vec::new();
    let mut depth = 0_usize;
    let mut matched = 0_usize;
    let mut open: Option<(usize, Fragment)> = None;
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|error| error.to_string())?;
        let after = reader.buffer_position() as usize;
        let start = |element: &quick_xml::events::BytesStart<'_>| Fragment {
            name: String::from_utf8_lossy(element.local_name().as_ref()).into_owned(),
            attributes: element
                .attributes()
                .flatten()
                .map(|attribute| {
                    (
                        String::from_utf8_lossy(attribute.key.as_ref()).into_owned(),
                        String::from_utf8_lossy(&attribute.value).into_owned(),
                    )
                })
                .collect(),
            source: String::new(),
        };
        match event {
            Event::Start(element) => {
                let fragment = start(&element);
                if depth == 0 {
                    root = source[before..after].to_owned();
                }
                if matched == path.len() && depth == path.len() && open.is_none() {
                    open = Some((before, fragment));
                } else if depth == matched && matched < path.len() && fragment.name == path[matched]
                {
                    matched += 1;
                }
                depth += 1;
            }
            Event::Empty(element) => {
                if depth == 0 {
                    root = source[before..after].replace("/>", ">");
                }
                if matched == path.len() && depth == path.len() {
                    let mut fragment = start(&element);
                    source[before..after].clone_into(&mut fragment.source);
                    found.push(fragment);
                }
            }
            Event::End(_) => {
                depth = depth.checked_sub(1).ok_or("unexpected closing element")?;
                if depth == path.len()
                    && let Some((from, mut fragment)) = open.take()
                {
                    source[from..after].clone_into(&mut fragment.source);
                    found.push(fragment);
                }
                if depth < matched {
                    matched = path.len() + 1;
                }
            }
            Event::DocType(_) => return Err("DOCTYPE declarations are not accepted".into()),
            Event::Eof => break,
            _ => {}
        }
    }
    Ok((root, found))
}

/// What a style applies to.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum StyleKind {
    Paragraph,
    Character,
    Table,
}

/// A style name as it compares with others, whatever their case.
pub(super) fn folded(name: &str) -> String {
    name.to_uppercase().to_lowercase()
}

/// Identifiers of the styles in the reference document. Word keeps names like
/// `heading 1` in every language, but derives identifiers from translations.
#[derive(Default)]
pub(super) struct StyleIds(HashMap<(StyleKind, String), String>);

impl StyleIds {
    fn read(styles: &xml::Element) -> Self {
        let named = styles.elements().filter(|style| style.name == "w:style");
        Self(
            named
                .filter_map(|style| {
                    let kind = match style.attr("w:type")? {
                        "paragraph" => StyleKind::Paragraph,
                        "character" => StyleKind::Character,
                        "table" => StyleKind::Table,
                        _ => return None,
                    };
                    let name = folded(style.child_val("w:name")?);
                    Some(((kind, name), style.attr("w:styleId")?.to_owned()))
                })
                .collect(),
        )
    }

    fn contains(&self, kind: StyleKind, name: &str) -> bool {
        self.0.contains_key(&(kind, folded(name)))
    }

    /// The identifier of a style, or the one it gets if it has to be added.
    pub(super) fn id(&self, kind: StyleKind, name: &str) -> String {
        self.0
            .get(&(kind, folded(name)))
            .cloned()
            .unwrap_or_else(|| name.split_whitespace().collect())
    }
}

/// The main document of a package, which the package itself names.
fn main_part<R: std::io::Read + std::io::Seek>(
    package: &mut Package<R>,
) -> Result<String, PackageError> {
    const ROOT: &str = "_rels/.rels";
    if package.contains(ROOT) {
        let source = package.read(ROOT)?;
        let source = String::from_utf8_lossy(&source);
        let (_, relationships) =
            fragments(&source, &["Relationships"]).map_err(PackageError::Xml)?;
        let named = relationships
            .iter()
            .filter(|relationship| {
                relationship
                    .attr("Type")
                    .is_some_and(|kind| kind.ends_with("/officeDocument"))
            })
            .find_map(|relationship| resolve_target("", relationship.attr("Target")?));
        if let Some(name) = named {
            return Ok(name);
        }
    }
    Ok(MAIN.to_owned())
}

/// The first element with this local name, as written.
fn first_element<'a>(source: &'a str, name: &str) -> Result<Option<&'a str>, String> {
    let mut reader = quick_xml::Reader::from_str(source);
    let mut open: Option<(usize, usize)> = None;
    let mut depth = 0_usize;
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|error| error.to_string())?;
        let after = reader.buffer_position() as usize;
        match event {
            Event::Start(element) => {
                if open.is_none() && element.local_name().as_ref() == name.as_bytes() {
                    open = Some((before, depth));
                }
                depth += 1;
            }
            Event::Empty(element)
                if open.is_none() && element.local_name().as_ref() == name.as_bytes() =>
            {
                return Ok(Some(&source[before..after]));
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if let Some((from, _)) = open.filter(|(_, level)| *level == depth) {
                    return Ok(Some(&source[from..after]));
                }
            }
            Event::Eof => return Ok(None),
            _ => {}
        }
    }
}

/// The package that supplies styles and page setup.
pub(super) struct Reference {
    pub(super) styles: StyleIds,
    parts: BTreeMap<String, Vec<u8>>,
    /// Media in the order of the archive.
    media: Vec<String>,
    section: Vec<Fragment>,
    /// Relationships of the main document that come along: those of headers,
    /// footers and pictures.
    relationships: Vec<Fragment>,
}

impl Reference {
    /// Whatever the reference document lacks comes from the default one. That
    /// may be everything, as in a package of another type.
    pub(super) fn open(
        source: Option<&[u8]>,
        context: &ConversionContext,
    ) -> Result<Self, ReferenceError> {
        let mut nodes = NodeBudget::for_reference_document();
        let mut media = Vec::new();
        let mut parts = DEFAULT_PARTS
            .iter()
            .map(|(name, content)| ((*name).to_owned(), content.as_bytes().to_vec()))
            .collect::<BTreeMap<_, _>>();
        if let Some(source) = source {
            let limits = PackageLimits::for_archive(context, source.len());
            let describe = |error: PackageError| ReferenceError::of_package(&error);
            let mut package = Package::open(Cursor::new(source), limits).map_err(describe)?;
            let main = main_part(&mut package).map_err(describe)?;
            // Page setup counts only under the usual name, as in Pandoc.
            if main != MAIN {
                parts.remove(MAIN);
            }
            let names = package
                .archive_order()
                .filter(|name| name.starts_with("word/") || *name == "docProps/app.xml")
                .map(str::to_owned)
                .collect::<Vec<_>>();
            media.extend(
                names
                    .iter()
                    .filter(|name| name.starts_with("word/media/"))
                    .cloned(),
            );
            for name in names {
                let bytes = package.read(&name).map_err(describe)?;
                if name.ends_with(".xml") || name.ends_with(".rels") {
                    crate::docx::xml::parse(&bytes, context.max_xml_depth(), &mut nodes)
                        .map_err(|error| ReferenceError::of_xml(&name, &error))?;
                }
                parts.insert(name, bytes);
            }
        }
        let mut reference = Self {
            styles: StyleIds::default(),
            parts,
            media,
            section: Vec::new(),
            relationships: Vec::new(),
        };
        let section = if reference.parts.contains_key(MAIN) {
            first_element(reference.text(MAIN)?, "sectPr")?
        } else {
            None
        };
        let section = section.unwrap_or(DEFAULT_SECTION);
        reference.section = fragments(section, &["sectPr"])?.1;
        let styles = reference.text("word/styles.xml")?;
        let styles = xml::parse(styles.as_bytes(), context.max_xml_depth(), &mut nodes)
            .map_err(|error| ReferenceError::of_xml("word/styles.xml", &error))?;
        reference.styles = StyleIds::read(&styles);
        let relationships = reference.text(MAIN_RELATIONSHIPS)?;
        let mut relationships = fragments(relationships, &["Relationships"])?.1;
        // Pandoc also keeps a relationship to a picture that is not there.
        relationships.retain(|relationship| {
            is_furniture(relationship)
                || is_picture(relationship)
                    && (relationship.attr("TargetMode") == Some("External")
                        || related_part(relationship)
                            .is_some_and(|part| reference.media.contains(&part)))
        });
        reference.relationships = relationships;
        for part in reference.furniture().filter_map(related_part) {
            if !reference.parts.contains_key(&part) {
                return Err(format!("reference document has no {part}").into());
            }
        }
        Ok(reference)
    }

    /// Relationships of headers and footers.
    fn furniture(&self) -> impl Iterator<Item = &Fragment> {
        self.relationships
            .iter()
            .filter(|relationship| is_furniture(relationship))
    }

    fn text(&self, name: &str) -> Result<&str, String> {
        let bytes = self
            .parts
            .get(name)
            .ok_or_else(|| format!("reference document has no {name}"))?;
        let text = std::str::from_utf8(bytes)
            .map_err(|_| format!("reference document: {name} is not UTF-8"))?;
        Ok(text.trim_start_matches('\u{feff}'))
    }

    /// Relationship numbers up to here belong to what comes along.
    fn last_reserved_id(&self) -> u64 {
        self.relationships
            .iter()
            .filter_map(|relationship| relationship.attr("Id")?.strip_prefix("rId")?.parse().ok())
            .max()
            .unwrap_or(0)
    }

    pub(super) fn first_free_id(&self) -> u64 {
        self.last_reserved_id() + BASE_RELATIONSHIPS.len() as u64 + 1
    }

    /// Width of the text on the page in points.
    pub(super) fn text_width(&self) -> f64 {
        /// Letter paper with the margins Word starts with.
        const DEFAULT: f64 = 420.0;
        let measure = |element: &str, attribute: &str| {
            self.section
                .iter()
                .find(|fragment| fragment.name == element)?
                .attr(attribute)?
                .trim()
                .parse::<i32>()
                .ok()
                .map(i64::from)
        };
        let width = (|| {
            Some(
                measure("pgSz", "w:w")?
                    - measure("pgMar", "w:left")?
                    - measure("pgMar", "w:right")?,
            )
        })();
        width
            .filter(|width| *width > 0)
            .map_or(DEFAULT, |width| (width / 20) as f64)
    }

    /// The page setup inside a paragraph, which ends a section there.
    pub(super) fn section_break(&self) -> String {
        let content = self.section.iter().map(|fragment| fragment.source.as_str());
        format!("<w:sectPr>{}</w:sectPr>", content.collect::<String>())
    }

    fn section_properties(&self) -> String {
        if self.section.is_empty() {
            return "<w:sectPr />".to_owned();
        }
        let mut output = "<w:sectPr>\n".to_owned();
        for fragment in &self.section {
            indent(&fragment.source, 2, &mut output);
        }
        output.push_str("</w:sectPr>");
        output
    }
}

/// Put each element of a fragment without text on a line of its own.
fn indent(source: &str, column: usize, output: &mut String) {
    let mut level = column;
    let mut rest = source.trim();
    while let Some(end) = rest.find('>') {
        let tag = rest[..=end].trim();
        let is_end = tag.starts_with("</");
        if is_end {
            level = level.saturating_sub(2);
        }
        output.push_str(&" ".repeat(level));
        output.push_str(tag);
        output.push('\n');
        if !is_end && !tag.ends_with("/>") {
            level += 2;
        }
        rest = rest[end + 1..].trim_start();
    }
}

/// Relationships of the main document in output order, last number first.
const BASE_RELATIONSHIPS: [(&str, &str); 8] = [
    ("numbering", "numbering.xml"),
    ("styles", "styles.xml"),
    ("settings", "settings.xml"),
    ("webSettings", "webSettings.xml"),
    ("fontTable", "fontTable.xml"),
    ("theme", "theme/theme1.xml"),
    ("footnotes", "footnotes.xml"),
    ("comments", "comments.xml"),
];

pub(crate) fn include_blocks(value: &MetaValue) -> Vec<Block> {
    match value {
        MetaValue::Blocks(blocks) => blocks.clone(),
        MetaValue::List(values) => values.iter().flat_map(include_blocks).collect(),
        MetaValue::Inlines(content) if !content.is_empty() => vec![Block::Para(content.clone())],
        MetaValue::String(text) if !text.is_empty() => {
            vec![Block::Para(vec![Inline::Str(text.clone())])]
        }
        MetaValue::Bool(_) | MetaValue::Inlines(_) | MetaValue::Map(_) | MetaValue::String(_) => {
            vec![]
        }
    }
}

pub(crate) fn metadata_inlines(value: &MetaValue) -> Vec<Inline> {
    match value {
        MetaValue::Inlines(content) => content.clone(),
        MetaValue::String(text) => vec![Inline::Str(text.clone())],
        MetaValue::Blocks(blocks) => match blocks.as_slice() {
            [Block::Plain(content) | Block::Para(content)] => content.clone(),
            _ => vec![],
        },
        MetaValue::Bool(_) | MetaValue::List(_) | MetaValue::Map(_) => vec![],
    }
}

pub(crate) fn metadata_text(value: &MetaValue) -> String {
    match value {
        MetaValue::Bool(true) => "True".to_owned(),
        MetaValue::Bool(false) => "False".to_owned(),
        MetaValue::Blocks(blocks) => super::tables::stringify_blocks(blocks),
        other => super::inlines::stringify(&metadata_inlines(other)),
    }
}

/// Paragraphs of a description, separated the way Office stores line ends.
pub(crate) fn description(blocks: &[Block]) -> String {
    let lines: Vec<_> = blocks
        .iter()
        .map(|block| super::tables::stringify_blocks(std::slice::from_ref(block)))
        .collect();
    lines.join("_x000d_\n")
}

/// Metadata as the presentation and OpenDocument properties take it: formatted
/// text, also from inside lists and maps, but no plain strings or truth values.
pub(crate) fn formatted_text(value: &MetaValue) -> String {
    match value {
        MetaValue::List(values) => values.iter().map(formatted_text).collect(),
        MetaValue::Map(values) => values.values().map(formatted_text).collect(),
        MetaValue::Inlines(_) | MetaValue::Blocks(_) => metadata_text(value),
        MetaValue::String(_) | MetaValue::Bool(_) => String::new(),
    }
}

/// Keywords for the document properties, which only a list provides.
pub(crate) fn keywords(value: &MetaValue, text: impl Fn(&MetaValue) -> String) -> String {
    let MetaValue::List(values) = value else {
        return String::new();
    };
    values.iter().map(text).collect::<Vec<_>>().join(", ")
}

pub(crate) fn author_names(value: &MetaValue) -> Vec<Vec<Inline>> {
    template::author_values(value)
        .into_iter()
        .map(metadata_inlines)
        .collect()
}

/// Authors for the document properties.
pub(crate) fn authors(value: &MetaValue) -> String {
    author_names(value)
        .iter()
        .map(|name| super::inlines::stringify(name))
        .collect::<Vec<_>>()
        .join("; ")
}

/// A title or name, which has to be a single paragraph.
pub(crate) fn name_text(value: &MetaValue) -> String {
    match value {
        MetaValue::Blocks(_) => super::inlines::stringify(&metadata_inlines(value)),
        _ => metadata_text(value),
    }
}

pub(crate) fn utc_timestamp() -> String {
    let seconds = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs())
        })
        // The last second of the year 9999.
        .min(253_402_300_799);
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

/// Whether a relationship names a header or a footer.
fn is_furniture(relationship: &Fragment) -> bool {
    relationship
        .attr("Type")
        .is_some_and(|kind| kind.ends_with("/header") || kind.ends_with("/footer"))
}

fn is_picture(relationship: &Fragment) -> bool {
    relationship
        .attr("Type")
        .and_then(|kind| kind.strip_prefix(OFFICE))
        == Some("/image")
}

/// Package path of the part that a relationship of the main document names.
fn related_part(relationship: &Fragment) -> Option<String> {
    resolve_target("word", relationship.attr("Target")?)
}

const CUSTOM_STYLE: &str = "w:customStyle=\"1\" w:styleId";

fn token_styles(known: &StyleIds, palette: &Palette<'_>) -> String {
    let mut output = String::new();
    // Word shades each run, so all of them carry the color behind the code.
    let shading = |color: Option<&str>| {
        color.map_or_else(String::new, |color| {
            format!(
                "<w:shd w:val=\"clear\" w:fill=\"{}\" />",
                color.trim_start_matches('#')
            )
        })
    };
    if !known.contains(StyleKind::Paragraph, "Source Code") {
        output.push_str(&format!(
        "<w:style w:type=\"paragraph\" {CUSTOM_STYLE}=\"SourceCode\"><w:name w:val=\"Source Code\" /><w:basedOn w:val=\"Normal\" /><w:link w:val=\"VerbatimChar\" /><w:pPr><w:wordWrap w:val=\"off\" />{}</w:pPr></w:style>",
        shading(palette.background)
        ));
    }
    for token in HIGHLIGHT_TOKENS {
        let name = format!("{token}Tok");
        if known.contains(StyleKind::Character, &name) {
            continue;
        }
        let look = palette.look(token);
        let mut run = String::new();
        if look.bold {
            run.push_str("<w:b />");
        }
        if look.italic {
            run.push_str("<w:i />");
        }
        if let Some(color) = look.color {
            let color = color.trim_start_matches('#');
            run.push_str(&format!("<w:color w:val=\"{color}\" />"));
        }
        if look.underlined {
            run.push_str("<w:u />");
        }
        run.push_str(&shading(look.background));
        output.push_str(&format!(
            "<w:style w:type=\"character\" {CUSTOM_STYLE}=\"{name}\"><w:name w:val=\"{name}\" /><w:basedOn w:val=\"VerbatimChar\" /><w:rPr>{run}</w:rPr></w:style>"
        ));
    }
    output
}

/// Whether a text is well-formed XML that can stand in the body: elements of
/// known namespaces and no text around them.
fn is_body_markup(source: &str) -> bool {
    let is_known = |name: &[u8]| {
        std::str::from_utf8(name)
            .ok()
            .and_then(|name| name.split_once(':'))
            .is_some_and(|(prefix, _)| {
                let declaration = format!("xmlns:{prefix}=");
                TEXT_NAMESPACES.contains(&declaration) || source.contains(&declaration)
            })
    };
    let mut reader = quick_xml::Reader::from_str(source);
    let mut depth = 0_usize;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) if is_known(element.name().as_ref()) => depth += 1,
            Ok(Event::Empty(element)) if is_known(element.name().as_ref()) => {}
            Ok(Event::Start(_) | Event::Empty(_) | Event::Decl(_) | Event::DocType(_)) => {
                return false;
            }
            Ok(Event::End(_)) => depth -= 1,
            Ok(Event::Text(text)) if depth == 0 => {
                if !text.iter().all(u8::is_ascii_whitespace) {
                    return false;
                }
            }
            Ok(Event::Eof) => return depth == 0,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

/// Renders metadata as runs and paragraphs.
struct MetadataWriter<'a, 'b> {
    writer: &'a mut DocumentWriter<'b>,
    run: super::RunFormat,
}

impl FragmentWriter for MetadataWriter<'_, '_> {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        Ok(crate::layout::text(
            &self.writer.inlines(inlines, &self.run),
        ))
    }

    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let format = super::BlockFormat::default();
        let elements = self.writer.blocks(blocks, &format, &self.run);
        Ok(crate::layout::text(&elements.join("\n")))
    }
}

impl DocumentWriter<'_> {
    fn metadata(&self, key: &str) -> Option<&MetaValue> {
        self.document.metadata.get(key)
    }

    fn language(&self) -> Option<String> {
        let template = &self.options.template;
        template
            .variables
            .text("lang")
            .map(|language| language.render(None))
            .or_else(|| self.metadata("lang").map(metadata_text))
            .filter(|language| !language.is_empty())
    }

    /// The main part, made from a template.
    pub(super) fn main_part(&mut self) -> Result<String, FormatError> {
        let direction = self
            .options
            .template
            .metadata
            .iter()
            .rev()
            .find(|(key, _)| key == "dir")
            .map(|(_, value)| metadata_text(value))
            .or_else(|| self.metadata("dir").map(metadata_text));
        let right_to_left = direction.as_deref() == Some("rtl");
        let run = super::RunFormat {
            language: self.language(),
            right_to_left,
            ..super::RunFormat::default()
        };
        let format = super::BlockFormat {
            right_to_left,
            ..super::BlockFormat::default()
        };
        let summary = match self.metadata("abstract") {
            Some(MetaValue::Blocks(blocks)) => blocks.clone(),
            Some(other) => {
                let content = metadata_inlines(other);
                if content.is_empty() {
                    vec![]
                } else {
                    vec![Block::Para(content)]
                }
            }
            None => vec![],
        };
        // Pandoc numbers the notes and links of the abstract first, then those
        // of the author after the date.
        let abstract_format = super::BlockFormat {
            style: Some(self.paragraph_style("Abstract")),
            ..format.clone()
        };
        let abstract_elements = self.blocks(&summary, &abstract_format, &run);
        let mut fields = TemplateContext::new();
        for key in ["title", "subtitle", "date", "author"] {
            let mut texts = Vec::new();
            let values = match self.metadata(key) {
                Some(value) if key == "author" => author_names(value),
                Some(value) => Some(metadata_inlines(value))
                    .filter(|content| !content.is_empty())
                    .into_iter()
                    .collect(),
                None => Vec::new(),
            };
            for content in values {
                let outer_note_context = std::mem::replace(
                    &mut self.note_context,
                    (right_to_left, run.language.clone(), false),
                );
                let runs = self.inlines(&content, &run);
                self.note_context = outer_note_context;
                texts.push(runs);
            }
            fields.insert(key, texts);
        }
        fields.insert("abstract", abstract_elements.join("\n"));
        // The language of a variable does not translate the title.
        let title = self.metadata("abstract-title").map_or_else(
            || {
                let language = self.metadata("lang").map(metadata_text);
                terms::abstract_title(&language.unwrap_or_default()).to_owned()
            },
            metadata_text,
        );
        fields.insert("abstract-title", escape(&title));
        let mut included = TemplateContext::new();
        if let Some(value) = self.metadata("include-before") {
            let blocks = include_blocks(value);
            let elements = self.blocks(&blocks, &format, &run);
            included.insert("include-before", elements);
        }
        for (name, list) in ["toc", "lof", "lot"]
            .into_iter()
            .zip(self.contents_lists(&run))
        {
            fields.insert(name, list.unwrap_or_default());
        }
        let document = self.document;
        let body = self.blocks(&document.blocks, &format, &run);
        if let Some(value) = self.metadata("include-after") {
            let blocks = include_blocks(value);
            let elements = self.blocks(&blocks, &format, &run);
            included.insert("include-after", elements);
        }
        for (name, style) in [
            ("title-style-id", "Title"),
            ("subtitle-style-id", "Subtitle"),
            ("author-style-id", "Author"),
            ("date-style-id", "Date"),
            ("abstract-title-style-id", "AbstractTitle"),
        ] {
            let id = self.reference.styles.id(StyleKind::Paragraph, style);
            fields.insert(name, escape(&id));
        }
        fields.insert("sectpr", self.reference.section_properties());
        let body = crate::layout::text(&body.join("\n"));
        fields.insert("body", body.clone());
        let mut variables = self.metadata_variables(run)?;
        variables.replace(included);
        let mut variables = template::with_user_variables(variables, self.options)?;
        for name in ["include-before", "include-after"] {
            self.keep_openxml(name, &mut variables);
        }
        variables.replace(fields);
        template::fill("docx", self.options, variables, body)
    }

    /// Leave out included texts that Word could not read. Pandoc puts them in
    /// the document, which breaks it.
    fn keep_openxml(&mut self, name: &str, variables: &mut TemplateContext) {
        let texts = variables.texts(name);
        let count = texts.len();
        let readable = texts
            .into_iter()
            .filter(|text| is_body_markup(&text.render(None)))
            .collect::<Vec<_>>();
        if readable.len() < count {
            self.context.warn(
                DiagnosticCode::InvalidResourceUri,
                format!("{name} is not OpenXML and is not rendered in DOCX output"),
                None,
            );
            variables.insert(name, readable);
        }
    }

    /// All metadata as a template can use it. This is also where Pandoc relates
    /// to the links in fields that the document does not show. Notes in them
    /// come to nothing.
    fn metadata_variables(
        &mut self,
        run: super::RunFormat,
    ) -> Result<TemplateContext, FormatError> {
        let (notes, comments) = (self.notes.clone(), self.comments.len());
        let metadata = &self.document.metadata;
        let earlier = self.context.take_warnings();
        let variables =
            TemplateContext::from_metadata(metadata, &mut MetadataWriter { writer: self, run });
        self.notes = notes;
        self.comments.truncate(comments);
        crate::math::drop_repeated_warnings(self.context, earlier);
        variables
    }

    /// Fields that Word fills in: contents, figures and tables.
    fn contents_lists(&self, run: &super::RunFormat) -> [Option<String>; 3] {
        let title = self
            .metadata("toc-title")
            .map_or_else(|| "Table of Contents".to_owned(), metadata_text);
        let (figures, tables) =
            terms::caption_list_titles(run.language.as_deref().unwrap_or_default());
        // Metadata can ask for these lists as well as the options.
        let is_wanted = |key: &str| match self.metadata(key) {
            Some(MetaValue::Bool(value)) => *value,
            Some(MetaValue::List(values)) => !values.is_empty(),
            Some(MetaValue::Map(_)) => true,
            Some(value) => !metadata_text(value).is_empty(),
            None => false,
        };
        [
            (
                self.options.table_of_contents || is_wanted("toc"),
                "Table of Contents",
                title,
                format!("TOC \\o \"1-{}\" \\h \\z \\u", self.options.toc_depth),
            ),
            (
                self.options.list_of_figures || is_wanted("lof"),
                "List of Figures",
                figures.to_owned(),
                "TOC \\h \\z \\t \"Image Caption\" \\c".to_owned(),
            ),
            (
                self.options.list_of_tables || is_wanted("lot"),
                "List of Tables",
                tables.to_owned(),
                "TOC \\h \\z \\t \"Table Caption\" \\c".to_owned(),
            ),
        ]
        .map(|(wanted, gallery, title, instruction)| {
            if !wanted {
                return None;
            }
            let heading_style = escape(&self.reference.styles.id(StyleKind::Paragraph, "TOC Heading"));
            let title = run.run(&format!(
                "<w:t xml:space=\"preserve\">{}</w:t>",
                escape(&title)
            ));
            Some(format!(
                "<w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val=\"{gallery}\" /><w:docPartUnique /></w:docPartObj></w:sdtPr><w:sdtContent><w:p><w:pPr><w:pStyle w:val=\"{heading_style}\" /></w:pPr>{title}</w:p><w:p><w:r><w:fldChar w:fldCharType=\"begin\" w:dirty=\"true\" /><w:instrText xml:space=\"preserve\">{}</w:instrText><w:fldChar w:fldCharType=\"separate\" /><w:fldChar w:fldCharType=\"end\" /></w:r></w:p></w:sdtContent></w:sdt>",
                escape(&instruction)
            ))
        })
    }

    fn styles(&self) -> Result<String, String> {
        let source = self.reference.text("word/styles.xml")?;
        let known = &self.reference.styles;
        let mut added = String::new();
        for name in self.custom_paragraph_styles.values() {
            if !known.contains(StyleKind::Paragraph, name) {
                added.push_str(&format!(
                    "<w:style w:type=\"paragraph\" {CUSTOM_STYLE}=\"{}\"><w:name w:val=\"{}\" /><w:basedOn w:val=\"BodyText\" /><w:qFormat /></w:style>",
                    escape(&known.id(StyleKind::Paragraph, name)),
                    escape(name)
                ));
            }
        }
        for name in self.custom_character_styles.values() {
            if !known.contains(StyleKind::Character, name) {
                added.push_str(&format!(
                    "<w:style w:type=\"character\" {CUSTOM_STYLE}=\"{}\"><w:name w:val=\"{}\" /><w:basedOn w:val=\"BodyTextChar\" /></w:style>",
                    escape(&known.id(StyleKind::Character, name)),
                    escape(name)
                ));
            }
        }
        let highlights = match &self.options.syntax_highlighting {
            SyntaxHighlighting::None => false,
            SyntaxHighlighting::Style(style) => BUILT_IN_STYLES.contains(&style.as_str()),
            SyntaxHighlighting::Theme(_)
            | SyntaxHighlighting::Default
            | SyntaxHighlighting::Idiomatic => true,
        };
        if highlights {
            let palette = Palette::of(&self.options.syntax_highlighting);
            added.push_str(&token_styles(known, &palette));
        }
        let (root, _) = fragments(source, &["styles"])?;
        let mut styles = without_declaration(source).to_owned();
        if let Some(end) = styles.rfind("</") {
            styles.insert_str(end, &added);
        } else {
            styles = format!("{root}{added}</w:styles>");
        }
        if let Some(language) = self.language() {
            styles = replace_language(&styles, &language);
        }
        Ok(format!("{DECLARATION}{styles}"))
    }

    fn settings(&self) -> Result<String, String> {
        let source = self.reference.text("word/settings.xml")?;
        let mut chosen = DEFAULT_SETTINGS
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect::<BTreeMap<_, _>>();
        let mut own = fragments(source, &["settings"])?.1;
        // Parts that a setting relates to do not come along.
        own.retain(|setting| !setting.source.contains("r:id="));
        // The first of several counts.
        for setting in own.into_iter().rev() {
            chosen.insert(setting.name, setting.source);
        }
        let ordered = SETTINGS_ORDER
            .split(' ')
            .filter_map(|name| chosen.get(name).map(String::as_str))
            .collect::<String>();
        Ok(format!(
            "{DECLARATION}<w:settings xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:r=\"{OFFICE}\" xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\" xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:w10=\"urn:schemas-microsoft-com:office:word\" xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:sl=\"http://schemas.openxmlformats.org/schemaLibrary/2006/main\">{ordered}</w:settings>"
        ))
    }

    fn numbering(&self) -> Result<String, String> {
        /// Numbers from here on are the writer's own.
        const FIRST_OWN_DEFINITION: u64 = 990;
        const FIRST_OWN_INSTANCE: u64 = 1000;
        let source = self.reference.text("word/numbering.xml")?;
        let (root, elements) = fragments(source, &["numbering"])?;
        let kept = |name: &str, attribute: &str, limit: u64| {
            elements
                .iter()
                .filter(|element| {
                    element.name == name
                        && element
                            .attr(attribute)
                            .and_then(|id| id.parse::<u64>().ok())
                            .is_some_and(|id| id < limit)
                })
                .map(|element| element.source.as_str())
                .collect::<String>()
        };
        let (definitions, instances) = self.lists.to_xml();
        Ok(format!(
            "{DECLARATION}{root}{}{definitions}{}{instances}</w:numbering>",
            kept("abstractNum", "w:abstractNumId", FIRST_OWN_DEFINITION),
            kept("num", "w:numId", FIRST_OWN_INSTANCE),
        ))
    }

    fn core_properties(&self) -> String {
        let text = |key: &str| self.metadata(key).map(metadata_text).unwrap_or_default();
        let without_bool = |key: &str| match self.metadata(key) {
            Some(MetaValue::Bool(_)) | None => String::new(),
            Some(value) => metadata_text(value),
        };
        let authors = self.metadata("author").map(authors).unwrap_or_default();
        let mut output = format!(
            "{DECLARATION}<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:title>{}</dc:title><dc:creator>{}</dc:creator>",
            escape(&match self.metadata("title") {
                Some(title @ MetaValue::Blocks(_)) => name_text(title),
                _ => without_bool("title"),
            }),
            escape(&authors),
        );
        for (key, tag) in [
            ("category", "cp:category"),
            ("description", "dc:description"),
            ("lang", "dc:language"),
            ("subject", "dc:subject"),
        ] {
            if self.metadata(key).is_some() {
                let content = match self.metadata(key) {
                    Some(MetaValue::Blocks(blocks)) if key == "description" => description(blocks),
                    _ if key == "description" => without_bool(key),
                    _ => text(key),
                };
                output.push_str(&format!("<{tag}>{}</{tag}>", escape(&content)));
            }
        }
        let timestamp = utc_timestamp();
        output.push_str(&format!(
            "<cp:keywords>{}</cp:keywords><dcterms:created xsi:type=\"dcterms:W3CDTF\">{timestamp}</dcterms:created><dcterms:modified xsi:type=\"dcterms:W3CDTF\">{timestamp}</dcterms:modified></cp:coreProperties>",
            escape(
                &self
                    .metadata("keywords")
                    .map(|value| keywords(value, metadata_text))
                    .unwrap_or_default()
            )
        ));
        output
    }

    fn custom_properties(&self) -> String {
        const CORE: [&str; 7] = [
            "title",
            "author",
            "keywords",
            "category",
            "description",
            "lang",
            "subject",
        ];
        let properties = self
            .document
            .metadata
            .iter()
            .filter(|(key, _)| !CORE.contains(&key.as_str()))
            .enumerate()
            .map(|(index, (key, value))| {
                format!(
                    "<property fmtid=\"{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}\" pid=\"{}\" name=\"{}\"><vt:lpwstr>{}</vt:lpwstr></property>",
                    index + 2,
                    escape(key),
                    escape(&metadata_text(value))
                )
            })
            .collect::<String>();
        format!(
            "{DECLARATION}<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties\" xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">{properties}</Properties>"
        )
    }

    /// Relationships of the document part and of the notes part.
    fn relationships(&self) -> (String, String) {
        let last = self.reference.last_reserved_id();
        let count = BASE_RELATIONSHIPS.len() as u64;
        let mut document = String::new();
        for (index, (kind, target)) in BASE_RELATIONSHIPS.iter().enumerate() {
            document.push_str(&format!(
                "<Relationship Type=\"{OFFICE}/{kind}\" Id=\"rId{}\" Target=\"{target}\" />",
                last + count - index as u64
            ));
        }
        for relationship in &self.reference.relationships {
            document.push_str(&relationship.source);
        }
        for picture in &self.pictures {
            document.push_str(&format!(
                "<Relationship Type=\"{OFFICE}/image\" Id=\"rId{}\" Target=\"media/{}\" />",
                picture.id, picture.file
            ));
        }
        let links = self
            .links
            .iter()
            .map(|(target, id)| {
                format!(
                    "<Relationship Type=\"{OFFICE}/hyperlink\" Id=\"rId{id}\" Target=\"{}\" TargetMode=\"External\" />",
                    escape(target)
                )
            })
            .collect::<String>();
        let wrap = |content: &str| {
            format!(
                "{DECLARATION}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{content}</Relationships>"
            )
        };
        (wrap(&format!("{document}{links}")), wrap(&links))
    }

    fn content_types(&self) -> String {
        const WORD: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
        const OFFICE_TYPE: &str = "application/vnd.openxmlformats-officedocument";
        let mut output = format!(
            "{DECLARATION}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\" /><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\" /><Default Extension=\"odttf\" ContentType=\"application/vnd.openxmlformats-officedocument.obfuscatedFont\" />"
        );
        let mut part = |name: &str, kind: &str| {
            output.push_str(&format!(
                "<Override PartName=\"/{}\" ContentType=\"{}\" />",
                escape(name),
                escape(kind)
            ));
        };
        for name in ["webSettings", "numbering", "settings"] {
            part(&format!("word/{name}.xml"), &format!("{WORD}.{name}+xml"));
        }
        part("word/theme/theme1.xml", &format!("{OFFICE_TYPE}.theme+xml"));
        part("word/fontTable.xml", &format!("{WORD}.fontTable+xml"));
        part(
            "docProps/app.xml",
            &format!("{OFFICE_TYPE}.extended-properties+xml"),
        );
        part(
            "docProps/core.xml",
            "application/vnd.openxmlformats-package.core-properties+xml",
        );
        part(
            "docProps/custom.xml",
            &format!("{OFFICE_TYPE}.custom-properties+xml"),
        );
        part("word/styles.xml", &format!("{WORD}.styles+xml"));
        part("word/document.xml", &format!("{WORD}.document.main+xml"));
        part("word/comments.xml", &format!("{WORD}.comments+xml"));
        part("word/footnotes.xml", &format!("{WORD}.footnotes+xml"));
        for relationship in self.reference.furniture() {
            let kind = relationship
                .attr("Type")
                .and_then(|kind| kind.rsplit('/').next())
                .unwrap_or_default();
            if let Some(name) = related_part(relationship) {
                part(&name, &format!("{WORD}.{kind}+xml"));
            }
        }
        for picture in &self.pictures {
            part(&format!("word/media/{}", picture.file), &picture.media_type);
        }
        for name in &self.reference.media {
            let kind = folio_core::media_types::of_path(name)
                .unwrap_or_else(|| "application/octet-stream".to_owned());
            part(name, &kind);
        }
        output.push_str("</Types>");
        output
    }

    pub(super) fn package(mut self, main_part: String) -> Result<Vec<u8>, String> {
        self.pictures
            .sort_by(|left, right| left.source.cmp(&right.source));
        let mut members = BTreeMap::new();
        for name in [
            "docProps/app.xml",
            "word/theme/theme1.xml",
            "word/fontTable.xml",
            "word/webSettings.xml",
        ] {
            members.insert(name.to_owned(), self.reference.parts[name].clone());
        }
        let furniture = self.reference.furniture().filter_map(related_part);
        let furniture = furniture.flat_map(|name| [relationships_part(&name), name]);
        for name in furniture.chain(self.reference.media.iter().cloned()) {
            if let Some(bytes) = self.reference.parts.get(&name) {
                members.insert(name, bytes.clone());
            }
        }
        let (document_relationships, note_relationships) = self.relationships();
        let mut insert = |name: &str, content: String| {
            members.insert(name.to_owned(), content.into_bytes());
        };
        insert("[Content_Types].xml", self.content_types());
        insert(
            "_rels/.rels",
            format!(
                "{DECLARATION}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{OFFICE}/officeDocument\" Target=\"word/document.xml\" /><Relationship Id=\"rId4\" Type=\"{OFFICE}/extended-properties\" Target=\"docProps/app.xml\" /><Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\" /><Relationship Id=\"rId5\" Type=\"{OFFICE}/custom-properties\" Target=\"docProps/custom.xml\" /></Relationships>"
            ),
        );
        insert("word/document.xml", main_part);
        insert("word/_rels/document.xml.rels", document_relationships);
        insert("word/_rels/footnotes.xml.rels", note_relationships);
        insert("word/styles.xml", self.styles()?);
        insert("word/settings.xml", self.settings()?);
        insert("word/numbering.xml", self.numbering()?);
        insert(
            "word/footnotes.xml",
            format!(
                "{DECLARATION}<w:footnotes {TEXT_NAMESPACES}><w:footnote w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator /></w:r></w:p></w:footnote><w:footnote w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator /></w:r></w:p></w:footnote>{}</w:footnotes>",
                self.notes.values().map(String::as_str).collect::<String>()
            ),
        );
        insert(
            "word/comments.xml",
            format!(
                "{DECLARATION}<w:comments {TEXT_NAMESPACES}>{}</w:comments>",
                self.comments.concat()
            ),
        );
        insert("docProps/core.xml", self.core_properties());
        insert("docProps/custom.xml", self.custom_properties());
        for picture in &self.pictures {
            members.insert(
                format!("word/media/{}", picture.file),
                picture.bytes.to_vec(),
            );
        }
        write_deterministic(&members).map_err(|error| error.to_string())
    }
}

fn without_declaration(source: &str) -> &str {
    let source = source.trim_start();
    match source.strip_prefix("<?xml") {
        Some(rest) => rest
            .split_once("?>")
            .map_or(source, |(_, rest)| rest.trim_start()),
        None => source,
    }
}

/// A language tag in its usual case, up to where it stops being one.
fn language_tag(language: &str) -> Option<String> {
    let mut parts = language.split(['-', '_']);
    let primary = parts.next()?;
    let is_alphabetic = |part: &str| part.bytes().all(|byte| byte.is_ascii_alphabetic());
    if !(2..=8).contains(&primary.len()) || !is_alphabetic(primary) {
        return None;
    }
    let mut tag = primary.to_ascii_lowercase();
    let mut in_extension = false;
    for part in parts {
        let is_alphanumeric = part.bytes().all(|byte| byte.is_ascii_alphanumeric());
        let written = match part.len() {
            _ if !is_alphanumeric => break,
            1 => {
                in_extension = true;
                part.to_ascii_lowercase()
            }
            2..=8 if in_extension => part.to_ascii_lowercase(),
            2 if is_alphabetic(part) => part.to_ascii_uppercase(),
            3 if part.bytes().all(|byte| byte.is_ascii_digit()) => part.to_owned(),
            4 if is_alphabetic(part) => {
                part[..1].to_ascii_uppercase() + &part[1..].to_ascii_lowercase()
            }
            4 if part.starts_with(|c: char| c.is_ascii_digit()) => part.to_ascii_lowercase(),
            5..=8 => part.to_ascii_lowercase(),
            _ => break,
        };
        tag.push('-');
        tag.push_str(&written);
    }
    Some(tag)
}

/// Set the document language in the default run properties. Word keeps one for
/// each group of scripts.
pub(super) fn replace_language(styles: &str, language: &str) -> String {
    let Some(tag) = language_tag(language) else {
        return styles.to_owned();
    };
    let slot = match tag.split('-').next() {
        Some("ja" | "ko" | "zh") => "w:eastAsia",
        Some("ar" | "he") => "w:bidi",
        _ => "w:val",
    };
    let Some(defaults) = styles.find("<w:docDefaults") else {
        return styles.to_owned();
    };
    let Some(start) = styles[defaults..]
        .find("<w:lang")
        .map(|index| index + defaults)
    else {
        return styles.to_owned();
    };
    let Some(end) = styles[start..].find('>').map(|index| index + start) else {
        return styles.to_owned();
    };
    let attributes = styles[start + "<w:lang".len()..end].trim_end_matches('/');
    let name = format!(" {slot}=");
    // Only a language that the reference document sets is replaced.
    let Some(from) = attributes.find(&name) else {
        return styles.to_owned();
    };
    let value = &attributes[from + name.len()..];
    let quote = value.chars().next().unwrap_or('"');
    let rest = value.get(1..).and_then(|value| value.split_once(quote));
    format!(
        "{}<w:lang{}{name}\"{tag}\"{}/>{}",
        &styles[..start],
        &attributes[..from],
        rest.map_or("", |(_, rest)| rest),
        &styles[end + 1..]
    )
}
