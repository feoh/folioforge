//! The reference document: its layouts, and what of it goes into the output.
use crate::{
    docx::{
        writer::package::{Fragment, fragments},
        xml::{self, Element},
    },
    package::{Package, PackageError, PackageLimits},
};
use folio_core::resource::ConversionContext;
use std::{collections::BTreeMap, io::Cursor};

/// English Metric Units per point.
pub(super) const EMU: i64 = 12_700;
/// Left margin that DrawingML supplies where a level names none.
const DEFAULT_MARGIN: i64 = 347_663;
const MASTER: &str = "ppt/slideMasters/slideMaster1.xml";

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
        let shape = xml::parse(fragment.source.as_bytes(), usize::MAX)?;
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
    /// Identifier of the slide number field on notes pages.
    pub(super) number_field: String,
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
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let limits = PackageLimits {
        max_members: context.max_package_members(),
        max_total_bytes: context.max_package_bytes(),
        max_xml_depth: context.max_xml_depth(),
        ..PackageLimits::default()
    };
    let describe = |error: PackageError| format!("reference document: {error}");
    let mut package = Package::open(Cursor::new(source), limits).map_err(describe)?;
    if !package.contains("ppt/presentation.xml") {
        return Err("reference document is not a PPTX package".into());
    }
    let names: Vec<_> = package
        .names()
        .filter(|name| is_kept(name))
        .map(str::to_owned)
        .collect();
    let mut parts = Vec::new();
    for name in names {
        let bytes = package.read(&name).map_err(describe)?;
        if name.ends_with(".xml") || name.ends_with(".rels") {
            xml::parse(&bytes, context.max_xml_depth())
                .map_err(|error| format!("reference document: {name}: {error}"))?;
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
    pub(super) fn open(source: Option<&[u8]>, context: &ConversionContext) -> Result<Self, String> {
        let defaults: BTreeMap<String, Vec<u8>> = DEFAULT_PARTS
            .iter()
            .map(|(name, content)| ((*name).to_owned(), content.as_bytes().to_vec()))
            .collect();
        let mut parts = match source {
            Some(source) => {
                let mut parts: BTreeMap<_, _> = read_parts(source, context)?.into_iter().collect();
                // A presentation without notes has no master for them.
                if !parts.contains_key("ppt/notesMasters/notesMaster1.xml") {
                    for (name, content) in &defaults {
                        if name.starts_with("ppt/notesMasters/") || name == "ppt/theme/theme2.xml" {
                            parts.insert(name.clone(), content.clone());
                        }
                    }
                }
                for name in [
                    "ppt/presProps.xml",
                    "ppt/viewProps.xml",
                    "ppt/tableStyles.xml",
                    "docProps/app.xml",
                ] {
                    parts
                        .entry(name.to_owned())
                        .or_insert_with(|| defaults[name].clone());
                }
                parts
            }
            None => defaults.clone(),
        };
        let layouts = read_layouts(&mut parts, &defaults)?;
        let master = xml::parse(text(&parts, MASTER)?.as_bytes(), context.max_xml_depth())?;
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
        let presentation_relationships =
            relationships(text(&parts, "ppt/_rels/presentation.xml.rels")?)?;
        let notes_master = xml::parse(
            text(&parts, "ppt/notesMasters/notesMaster1.xml")?.as_bytes(),
            context.max_xml_depth(),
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
            number_field,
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

/// The layouts that slides use, by lower-case name. Those that the reference
/// document lacks are added to it from the default one.
fn read_layouts(
    parts: &mut BTreeMap<String, Vec<u8>>,
    defaults: &BTreeMap<String, Vec<u8>>,
) -> Result<BTreeMap<String, SlideLayout>, String> {
    const DIRECTORY: &str = "ppt/slideLayouts/";
    let files = |parts: &BTreeMap<String, Vec<u8>>| -> Result<BTreeMap<String, String>, String> {
        let mut found = BTreeMap::new();
        for name in parts.keys() {
            if let Some(file) = name.strip_prefix(DIRECTORY)
                && !file.contains('/')
                && let Some(layout) = layout_name(text(parts, name)?)?
            {
                found.entry(layout).or_insert_with(|| file.to_owned());
            }
        }
        Ok(found)
    };
    let mut found = files(parts)?;
    let supplied = files(defaults)?;
    for name in LAYOUT_NAMES {
        let name = name.to_lowercase();
        if found.contains_key(&name) {
            continue;
        }
        let source = &supplied[&name];
        let number = (1..)
            .find(|number| !parts.contains_key(&format!("{DIRECTORY}slideLayout{number}.xml")))
            .unwrap_or(1);
        let file = format!("slideLayout{number}.xml");
        parts.insert(
            format!("{DIRECTORY}{file}"),
            defaults[&format!("{DIRECTORY}{source}")].clone(),
        );
        parts.insert(
            format!("{DIRECTORY}_rels/{file}.rels"),
            defaults[&format!("{DIRECTORY}_rels/{source}.rels")].clone(),
        );
        add_to_master(parts, &file)?;
        found.insert(name, file);
    }
    let master = placeholders(text(parts, MASTER)?, "sldMaster")?;
    LAYOUT_NAMES
        .iter()
        .map(|name| {
            let name = name.to_lowercase();
            let file = found[&name].clone();
            let source = text(parts, &format!("{DIRECTORY}{file}"))?;
            let layout = SlideLayout {
                placeholders: placeholders(source, "sldLayout")?,
                file,
                master: master.clone(),
            };
            Ok((name, layout))
        })
        .collect()
}

fn add_to_master(parts: &mut BTreeMap<String, Vec<u8>>, file: &str) -> Result<(), String> {
    const RELATIONSHIPS: &str = "ppt/slideMasters/_rels/slideMaster1.xml.rels";
    let source = text(parts, RELATIONSHIPS)?;
    let number = relationships(source)?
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
