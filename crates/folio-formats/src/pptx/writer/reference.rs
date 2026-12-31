//! The reference document: its layouts, and what of it goes into the output.
use crate::{
    docx::{
        writer::package::{Fragment, fragments},
        xml::{self, Element},
    },
    package::{NodeBudget, Package, PackageError, PackageLimits, ReferenceError},
};
use folio_core::resource::ConversionContext;
use std::{collections::BTreeMap, io::Cursor};

/// English Metric Units per point.
pub(super) const EMU: i64 = 12_700;
/// Left margin that DrawingML supplies where a level names none.
const DEFAULT_MARGIN: i64 = 347_663;
const MASTER: &str = "ppt/slideMasters/slideMaster1.xml";
const PRESENTATION: &str = "ppt/presentation.xml";

macro_rules! reference_parts {
    ($($name:literal => $file:literal,)*) => {
        [$(($name, include_str!(concat!("../reference/", $file)))),*]
    };
}

const DEFAULT_PARTS: [(&str, &str); 34] = reference_parts! {
    "docProps/app.xml" => "docProps-app.xml",
    "ppt/presentation.xml" => "ppt-presentation.xml",
    "ppt/_rels/presentation.xml.rels" => "ppt-rels-presentation.xml.rels",
    "ppt/presProps.xml" => "ppt-presProps.xml",
    "ppt/viewProps.xml" => "ppt-viewProps.xml",
    "ppt/tableStyles.xml" => "ppt-tableStyles.xml",
    "ppt/theme/theme1.xml" => "ppt-theme-theme1.xml",
    "ppt/theme/theme2.xml" => "ppt-theme-theme2.xml",
    "ppt/slideMasters/slideMaster1.xml" => "ppt-slideMasters-slideMaster1.xml",
    "ppt/slideMasters/_rels/slideMaster1.xml.rels" => "ppt-slideMasters-rels-slideMaster1.xml.rels",
    "ppt/notesMasters/notesMaster1.xml" => "ppt-notesMasters-notesMaster1.xml",
    "ppt/notesMasters/_rels/notesMaster1.xml.rels" => "ppt-notesMasters-rels-notesMaster1.xml.rels",
    "ppt/slideLayouts/slideLayout1.xml" => "ppt-slideLayouts-slideLayout1.xml",
    "ppt/slideLayouts/slideLayout2.xml" => "ppt-slideLayouts-slideLayout2.xml",
    "ppt/slideLayouts/slideLayout3.xml" => "ppt-slideLayouts-slideLayout3.xml",
    "ppt/slideLayouts/slideLayout4.xml" => "ppt-slideLayouts-slideLayout4.xml",
    "ppt/slideLayouts/slideLayout5.xml" => "ppt-slideLayouts-slideLayout5.xml",
    "ppt/slideLayouts/slideLayout6.xml" => "ppt-slideLayouts-slideLayout6.xml",
    "ppt/slideLayouts/slideLayout7.xml" => "ppt-slideLayouts-slideLayout7.xml",
    "ppt/slideLayouts/slideLayout8.xml" => "ppt-slideLayouts-slideLayout8.xml",
    "ppt/slideLayouts/slideLayout9.xml" => "ppt-slideLayouts-slideLayout9.xml",
    "ppt/slideLayouts/slideLayout10.xml" => "ppt-slideLayouts-slideLayout10.xml",
    "ppt/slideLayouts/slideLayout11.xml" => "ppt-slideLayouts-slideLayout11.xml",
    "ppt/slideLayouts/_rels/slideLayout1.xml.rels" => "ppt-slideLayouts-rels-slideLayout1.xml.rels",
    "ppt/slideLayouts/_rels/slideLayout2.xml.rels" => "ppt-slideLayouts-rels-slideLayout2.xml.rels",
    "ppt/slideLayouts/_rels/slideLayout3.xml.rels" => "ppt-slideLayouts-rels-slideLayout3.xml.rels",
    "ppt/slideLayouts/_rels/slideLayout4.xml.rels" => "ppt-slideLayouts-rels-slideLayout4.xml.rels",
    "ppt/slideLayouts/_rels/slideLayout5.xml.rels" => "ppt-slideLayouts-rels-slideLayout5.xml.rels",
    "ppt/slideLayouts/_rels/slideLayout6.xml.rels" => "ppt-slideLayouts-rels-slideLayout6.xml.rels",
    "ppt/slideLayouts/_rels/slideLayout7.xml.rels" => "ppt-slideLayouts-rels-slideLayout7.xml.rels",
    "ppt/slideLayouts/_rels/slideLayout8.xml.rels" => "ppt-slideLayouts-rels-slideLayout8.xml.rels",
    "ppt/slideLayouts/_rels/slideLayout9.xml.rels" => "ppt-slideLayouts-rels-slideLayout9.xml.rels",
    "ppt/slideLayouts/_rels/slideLayout10.xml.rels" => "ppt-slideLayouts-rels-slideLayout10.xml.rels",
    "ppt/slideLayouts/_rels/slideLayout11.xml.rels" => "ppt-slideLayouts-rels-slideLayout11.xml.rels",
};

/// What the default reference document has besides, to be a package of its own.
const PACKAGE_PARTS: [(&str, &str); 2] = reference_parts! {
    "[Content_Types].xml" => "content-types.xml",
    "_rels/.rels" => "package.rels.xml",
};

/// All parts of the default reference document.
pub(crate) fn reference_parts() -> impl Iterator<Item = (&'static str, &'static str)> {
    PACKAGE_PARTS.into_iter().chain(DEFAULT_PARTS)
}

/// Position and size in whole points.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Frame {
    pub(super) x: i64,
    pub(super) y: i64,
    pub(super) width: i64,
    pub(super) height: i64,
}

/// A placeholder of a layout, as its source.
#[derive(Clone, Debug)]
pub(super) struct Placeholder {
    kind: String,
    /// Start tag and children of the shape.
    children: Vec<(String, String)>,
    pub(super) shape_id: String,
    frame: Option<Frame>,
}

impl Placeholder {
    fn read(fragment: &Fragment) -> Result<Option<Self>, String> {
        let shape = xml::parse(
            fragment.source.as_bytes(),
            usize::MAX,
            &mut NodeBudget::for_reference_document(),
        )?;
        let Some(placeholder) = shape.path(&["p:nvSpPr", "p:nvPr", "p:ph"]) else {
            return Ok(None);
        };
        let children = fragments(&fragment.source, &["sp"])?
            .1
            .into_iter()
            .map(|child| (child.name, child.source))
            .collect();
        Ok(Some(Self {
            kind: placeholder.attr("type").unwrap_or("obj").to_owned(),
            children,
            shape_id: shape
                .path(&["p:nvSpPr", "p:cNvPr"])
                .and_then(|properties| properties.attr("id"))
                .unwrap_or_default()
                .to_owned(),
            frame: frame(&shape),
        }))
    }

    /// The shape with other text, and with its place if that is given.
    pub(super) fn filled(&self, body: &str, properties: Option<&str>) -> String {
        let mut output = String::from("<p:sp>");
        for (name, source) in &self.children {
            output.push_str(match (name.as_str(), properties) {
                ("txBody", _) => body,
                ("spPr", Some(properties)) => properties,
                _ => source,
            });
        }
        output.push_str("</p:sp>");
        output
    }
}

fn frame(shape: &Element) -> Option<Frame> {
    let transform = shape.path(&["p:spPr", "a:xfrm"])?;
    let measure = |element: &str, attribute: &str| {
        let value = transform.child(element)?.attr(attribute)?;
        Some(value.parse::<i64>().ok()?.div_euclid(EMU))
    };
    Some(Frame {
        x: measure("a:off", "x")?,
        y: measure("a:off", "y")?,
        width: measure("a:ext", "cx")?,
        height: measure("a:ext", "cy")?,
    })
}

fn placeholders(source: &str, root: &str) -> Result<Vec<Placeholder>, String> {
    let shapes = fragments(source, &[root, "cSld", "spTree"])?.1;
    let mut output = Vec::new();
    for shape in shapes.iter().filter(|shape| shape.name == "sp") {
        output.extend(Placeholder::read(shape)?);
    }
    Ok(output)
}

/// A slide layout and where the master puts what the layout does not place.
#[derive(Clone, Debug)]
pub(super) struct SlideLayout {
    /// File name inside `ppt/slideLayouts`.
    pub(super) file: String,
    /// Properties of the group that holds all shapes, which slides repeat.
    pub(super) tree: String,
    placeholders: Vec<Placeholder>,
    master: Vec<Placeholder>,
}

impl SlideLayout {
    /// The placeholder of one of these types with `index` others before it.
    pub(super) fn placeholder(&self, kinds: &[&str], index: usize) -> Option<&Placeholder> {
        self.placeholders
            .iter()
            .filter(|placeholder| kinds.contains(&placeholder.kind.as_str()))
            .nth(index)
    }

    pub(super) fn frame(&self, kinds: &[&str], index: usize) -> Frame {
        let placeholder = self.placeholder(kinds, index);
        placeholder
            .and_then(|placeholder| placeholder.frame)
            .or_else(|| {
                let kinds: &[&str] = if kinds.contains(&"obj") {
                    &["body", "obj"]
                } else {
                    kinds
                };
                self.master
                    .iter()
                    .find(|placeholder| kinds.contains(&placeholder.kind.as_str()))?
                    .frame
            })
            .unwrap_or_default()
    }
}

/// Relationship as in a `.rels` part.
#[derive(Clone, Debug)]
pub(super) struct Relationship {
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) target: String,
}

pub(super) struct Reference {
    pub(super) parts: BTreeMap<String, Vec<u8>>,
    layouts: BTreeMap<String, SlideLayout>,
    /// Left margin of each list level in the master's general text style.
    margins: Vec<Option<i64>>,
    pub(super) presentation_root: String,
    pub(super) presentation: Vec<Fragment>,
    pub(super) presentation_relationships: Vec<Relationship>,
    /// Width and height of a slide in EMU.
    pub(super) slide_size: (f64, f64),
    /// Identifier of the slide number field on notes pages.
    pub(super) number_field: String,
    /// The style that the reference document gives to new tables.
    pub(super) table_style: Option<String>,
    /// Highest number of an image that comes along.
    pub(super) last_image: usize,
    /// Slide layouts in the order of the archive.
    pub(super) layout_parts: Vec<String>,
    /// Layouts taken from the default document.
    pub(super) missing_layouts: Vec<&'static str>,
}

fn is_kept(name: &str) -> bool {
    let is_numbered = |rest: &str| rest.starts_with(|c: char| c.is_ascii_digit());
    matches!(
        name,
        "docProps/app.xml"
            | "ppt/presentation.xml"
            | "ppt/_rels/presentation.xml.rels"
            | "ppt/presProps.xml"
            | "ppt/viewProps.xml"
            | "ppt/tableStyles.xml"
            | "ppt/slideMasters/slideMaster1.xml"
            | "ppt/slideMasters/_rels/slideMaster1.xml.rels"
            | "ppt/notesMasters/notesMaster1.xml"
            | "ppt/notesMasters/_rels/notesMaster1.xml.rels"
    ) || name.starts_with("ppt/theme/")
        || name.starts_with("ppt/fonts/")
        || [
            "ppt/slideLayouts/slideLayout",
            "ppt/slideLayouts/_rels/slideLayout",
            "ppt/media/image",
        ]
        .iter()
        .any(|prefix| name.strip_prefix(prefix).is_some_and(is_numbered))
}

fn text<'a>(parts: &'a BTreeMap<String, Vec<u8>>, name: &str) -> Result<&'a str, String> {
    let bytes = parts
        .get(name)
        .ok_or_else(|| format!("reference document has no {name}"))?;
    let text = std::str::from_utf8(bytes)
        .map_err(|_| format!("reference document: {name} is not UTF-8"))?;
    Ok(text.trim_start_matches('\u{feff}'))
}

fn read_parts(
    source: &[u8],
    context: &ConversionContext,
) -> Result<Vec<(String, Vec<u8>)>, ReferenceError> {
    let limits = PackageLimits::for_archive(context, source.len());
    let mut nodes = NodeBudget::for_reference_document();
    let describe = |error: PackageError| ReferenceError::of_package(&error);
    let mut package = Package::open(Cursor::new(source), limits).map_err(describe)?;
    let names: Vec<_> = package
        .archive_order()
        .filter(|name| is_kept(name))
        .map(str::to_owned)
        .collect();
    let mut parts = Vec::new();
    for name in names {
        let bytes = package.read(&name).map_err(describe)?;
        if name.ends_with(".xml") || name.ends_with(".rels") {
            xml::parse(&bytes, context.max_xml_depth(), &mut nodes).map_err(|error| {
                if name == PRESENTATION {
                    let reason = format!("reference document: {name}: {error}");
                    ReferenceError::missing(reason)
                } else {
                    ReferenceError::of_xml(&name, &error)
                }
            })?;
        }
        parts.push((name, bytes));
    }
    Ok(parts)
}

pub(super) fn relationships(source: &str) -> Result<Vec<Relationship>, String> {
    Ok(fragments(source, &["Relationships"])?
        .1
        .iter()
        .filter_map(|relationship| {
            Some(Relationship {
                id: relationship.attr("Id")?.to_owned(),
                kind: relationship.attr("Type")?.to_owned(),
                target: relationship.attr("Target")?.to_owned(),
            })
        })
        .collect())
}

impl Reference {
    pub(super) fn open(
        source: Option<&[u8]>,
        context: &ConversionContext,
    ) -> Result<Self, ReferenceError> {
        let defaults: BTreeMap<String, Vec<u8>> = DEFAULT_PARTS
            .iter()
            .map(|(name, content)| ((*name).to_owned(), content.as_bytes().to_vec()))
            .collect();
        // Whatever the reference document lacks comes from the default one.
        let own = match source {
            Some(source) => read_parts(source, context)?,
            None => Vec::new(),
        };
        let mut layout_parts: Vec<String> = Vec::new();
        for name in own.iter().map(|(name, _)| name).chain(defaults.keys()) {
            if layout_file(name).is_some() && !layout_parts.contains(name) {
                layout_parts.push(name.clone());
            }
        }
        let (parts, missing_layouts) = match source {
            Some(_) => supply_layouts(own.into_iter().collect(), &defaults)?,
            None => (defaults, Vec::new()),
        };
        let last_image = parts
            .keys()
            .filter_map(|name| {
                let file = name.strip_prefix("ppt/media/image")?;
                let digits = file.find(|c: char| !c.is_ascii_digit())?;
                file[..digits].parse().ok()
            })
            .max()
            .unwrap_or(0);
        let layouts = read_layouts(&parts)?;
        let table_styles = text(&parts, "ppt/tableStyles.xml")?;
        let mut nodes = NodeBudget::for_reference_document();
        let table_style = xml::parse(table_styles.as_bytes(), context.max_xml_depth(), &mut nodes)?
            .attr("def")
            .map(str::to_owned);
        let master = xml::parse(
            text(&parts, MASTER)?.as_bytes(),
            context.max_xml_depth(),
            &mut nodes,
        )?;
        let style = master.path(&["p:txStyles", "p:otherStyle"]);
        let margins = (1..=9)
            .map(|level| {
                let level = style?.child(&format!("a:lvl{level}pPr"))?;
                Some(
                    level
                        .attr("marL")
                        .and_then(|margin| margin.parse().ok())
                        .unwrap_or(DEFAULT_MARGIN),
                )
            })
            .collect();
        let (presentation_root, presentation) =
            fragments(text(&parts, "ppt/presentation.xml")?, &["presentation"])?;
        let size = presentation.iter().find(|child| child.name == "sldSz");
        let measure = |name: &str| {
            let value = size?.attr(name)?.parse::<f64>().ok()?;
            (value > 0.0).then_some(value)
        };
        let slide_size = measure("cx").zip(measure("cy")).ok_or_else(|| {
            ReferenceError::missing("reference document does not say how large its slides are")
        })?;
        let presentation_relationships =
            relationships(text(&parts, "ppt/_rels/presentation.xml.rels")?)?;
        let notes_master = xml::parse(
            text(&parts, "ppt/notesMasters/notesMaster1.xml")?.as_bytes(),
            context.max_xml_depth(),
            &mut nodes,
        )?;
        let number_field = slide_number_field(&notes_master)
            .ok_or("reference document has no slide number field in its notes master")?
            .to_owned();
        Ok(Self {
            layouts,
            margins,
            presentation_root,
            presentation,
            presentation_relationships,
            slide_size,
            number_field,
            table_style,
            last_image,
            layout_parts,
            missing_layouts,
            parts,
        })
    }

    pub(super) fn layout(&self, name: &str) -> Result<&SlideLayout, String> {
        self.layouts
            .get(&name.to_lowercase())
            .ok_or_else(|| format!("reference document has no layout named {name}"))
    }

    /// Left margin of a list level in EMU.
    pub(super) fn margin(&self, level: usize) -> Option<i64> {
        self.margins.get(level).copied().flatten()
    }
}

fn slide_number_field(element: &Element) -> Option<&str> {
    if element.name == "a:fld" && element.attr("type") == Some("slidenum") {
        return element.attr("id");
    }
    element.elements().find_map(slide_number_field)
}

pub(super) const LAYOUT_NAMES: [&str; 7] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Two Content",
    "Comparison",
    "Content with Caption",
    "Blank",
];

fn layout_name(source: &str) -> Result<Option<String>, String> {
    Ok(fragments(source, &["sldLayout"])?
        .1
        .iter()
        .find(|child| child.name == "cSld")
        .and_then(|slide| slide.attr("name"))
        .map(str::to_lowercase))
}

const LAYOUTS: &str = "ppt/slideLayouts/";

/// Contents of a package by name.
type Parts = BTreeMap<String, Vec<u8>>;

/// File name of a slide layout part, without the directory.
fn layout_file(name: &str) -> Option<&str> {
    name.strip_prefix(LAYOUTS)
        .filter(|file| !file.contains('/'))
}

/// Files of the layouts by lower-case name.
fn layout_files(parts: &BTreeMap<String, Vec<u8>>) -> Result<BTreeMap<String, String>, String> {
    let mut found = BTreeMap::new();
    for name in parts.keys() {
        if let Some(file) = layout_file(name)
            && let Some(layout) = layout_name(text(parts, name)?)?
        {
            found.entry(layout).or_insert_with(|| file.to_owned());
        }
    }
    Ok(found)
}

/// The parts of the reference document over those of the default one. Layouts
/// that slides need and the reference document does not name replace the file
/// that has their number.
fn supply_layouts(own: Parts, defaults: &Parts) -> Result<(Parts, Vec<&'static str>), String> {
    let named = layout_files(&own)?;
    let supplied = layout_files(defaults)?;
    let mut parts = defaults.clone();
    parts.extend(own);
    let mut missing = Vec::new();
    for name in LAYOUT_NAMES {
        let key = name.to_lowercase();
        if named.contains_key(&key) {
            continue;
        }
        let file = &supplied[&key];
        for part in [
            format!("{LAYOUTS}{file}"),
            format!("{LAYOUTS}_rels/{file}.rels"),
        ] {
            let content = defaults[&part].clone();
            parts.insert(part, content);
        }
        add_to_master(&mut parts, file)?;
        missing.push(name);
    }
    Ok((parts, missing))
}

/// The layouts that slides use, by lower-case name.
fn read_layouts(
    parts: &BTreeMap<String, Vec<u8>>,
) -> Result<BTreeMap<String, SlideLayout>, String> {
    let found = layout_files(parts)?;
    let master = placeholders(text(parts, MASTER)?, "sldMaster")?;
    LAYOUT_NAMES
        .iter()
        .map(|name| {
            let name = name.to_lowercase();
            let file = found[&name].clone();
            let source = text(parts, &format!("{LAYOUTS}{file}"))?;
            let tree = fragments(source, &["sldLayout", "cSld", "spTree"])?
                .1
                .into_iter()
                .filter(|child| matches!(child.name.as_str(), "nvGrpSpPr" | "grpSpPr"))
                .map(|child| child.source)
                .collect();
            let layout = SlideLayout {
                tree,
                placeholders: placeholders(source, "sldLayout")?,
                file,
                master: master.clone(),
            };
            Ok((name, layout))
        })
        .collect()
}

/// Relate the slide master to a layout, unless it is already.
fn add_to_master(parts: &mut BTreeMap<String, Vec<u8>>, file: &str) -> Result<(), String> {
    const RELATIONSHIPS: &str = "ppt/slideMasters/_rels/slideMaster1.xml.rels";
    let source = text(parts, RELATIONSHIPS)?;
    let known = relationships(source)?;
    if known
        .iter()
        .any(|relationship| relationship.target.rsplit('/').next() == Some(file))
    {
        return Ok(());
    }
    let number = known
        .iter()
        .filter_map(|relationship| relationship.id.strip_prefix("rId")?.parse::<u64>().ok())
        .max()
        .unwrap_or(0)
        + 1;
    let entry = format!(
        "<Relationship Id=\"rId{number}\" Type=\"{}/slideLayout\" Target=\"../slideLayouts/{file}\" />",
        super::OFFICE
    );
    let relationships = inserted(source, "</Relationships>", &entry)?;
    let master = text(parts, MASTER)?;
    let last_id = fragments(master, &["sldMaster", "sldLayoutIdLst"])?
        .1
        .iter()
        .filter_map(|layout| layout.attr("id")?.parse::<u64>().ok())
        .max()
        .unwrap_or(2_147_483_648);
    let entry = format!(
        "<p:sldLayoutId id=\"{}\" r:id=\"rId{number}\" />",
        last_id + 1
    );
    let master = inserted(master, "</p:sldLayoutIdLst>", &entry)?;
    parts.insert(RELATIONSHIPS.to_owned(), relationships.into_bytes());
    parts.insert(MASTER.to_owned(), master.into_bytes());
    Ok(())
}

fn inserted(source: &str, before: &str, content: &str) -> Result<String, String> {
    let position = source
        .find(before)
        .ok_or_else(|| format!("reference document: slide master has no {before}"))?;
    let (head, tail) = source.split_at(position);
    Ok(format!("{head}{content}{tail}"))
}
